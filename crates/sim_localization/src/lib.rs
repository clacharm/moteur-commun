//! Textes traduits, lus dans un fichier TOML par langue.
//!
//! ```
//! use sim_localization::Translations;
//! let en = "schema_version = 1\nlocale = \"en\"\n[messages]\n\"stock.left\" = \"Left: {count}\"";
//! let fr = "schema_version = 1\nlocale = \"fr\"\n[messages]\n\"stock.left\" = \"Reste : {count}\"";
//! let texts = Translations::new("en", [en, fr]).unwrap();
//! assert!(texts.problems().is_empty());
//! let language = texts.choose("fr_FR.UTF-8");
//! assert_eq!(texts.text(language, "stock.left", &[("count", &3)]), "Reste : 3");
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display};

/// Version du format des fichiers de langue.
pub const SCHEMA_VERSION: i64 = 1;

/// Fichier de langue illisible. Les messages s'adressent aux traducteurs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Le document n'est pas du TOML valide.
    Syntax(String),
    /// Champ absent, inconnu ou du mauvais type.
    Field(String),
    /// Version du format non prise en charge.
    Version(i64),
    /// Accolades mal fermées ou nom de paramètre invalide.
    Placeholder {
        /// Langue du fichier.
        locale: String,
        /// Clé du texte.
        key: String,
    },
    /// La même clé est définie par deux fichiers de la même langue.
    DuplicateKey {
        /// Langue du fichier.
        locale: String,
        /// Clé du texte.
        key: String,
    },
    /// Aucun fichier ne fournit la langue de référence.
    MissingReference(String),
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(detail) => write!(f, "invalid TOML: {detail}"),
            Self::Field(name) => write!(f, "missing, unknown or invalid field: {name}"),
            Self::Version(version) => write!(f, "unsupported schema_version: {version}"),
            Self::Placeholder { locale, key } => write!(f, "{locale}: invalid {{placeholder}} in \"{key}\""),
            Self::DuplicateKey { locale, key } => write!(f, "{locale}: \"{key}\" is defined twice"),
            Self::MissingReference(locale) => write!(f, "no file for the reference language \"{locale}\""),
        }
    }
}
impl std::error::Error for Error {}

/// Écart entre une traduction et la langue de référence.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    /// Texte à traduire : la langue de référence s'affiche à la place.
    Missing {
        /// Langue incomplète.
        locale: String,
        /// Clé du texte.
        key: String,
    },
    /// Clé absente de la langue de référence, souvent une faute de frappe.
    Unknown {
        /// Langue concernée.
        locale: String,
        /// Clé du texte.
        key: String,
    },
    /// Les paramètres diffèrent de ceux du texte de référence.
    Placeholders {
        /// Langue concernée.
        locale: String,
        /// Clé du texte.
        key: String,
    },
}

impl Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { locale, key } => write!(f, "{locale}: \"{key}\" is not translated"),
            Self::Unknown { locale, key } => write!(f, "{locale}: \"{key}\" does not exist in the reference"),
            Self::Placeholders { locale, key } => {
                write!(
                    f,
                    "{locale}: \"{key}\" does not use the same {{placeholders}} as the reference"
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Literal(String),
    Argument(String),
}

type Messages = BTreeMap<String, Vec<Part>>;

/// Textes de toutes les langues. La langue est choisie à chaque lecture :
/// en changer ne touche jamais à l'état simulé.
#[derive(Debug, Clone)]
pub struct Translations {
    reference: String,
    locales: BTreeMap<String, Messages>,
}

impl Translations {
    /// Lit les fichiers. Plusieurs fichiers d'une même langue se complètent,
    /// par exemple ceux du moteur et ceux de l’application.
    ///
    /// # Errors
    /// Refuse un fichier invalide, une clé en double ou une référence absente.
    pub fn new<'a>(reference: &str, files: impl IntoIterator<Item = &'a str>) -> Result<Self, Error> {
        let reference = normalize(reference);
        let mut locales: BTreeMap<String, Messages> = BTreeMap::new();
        for file in files {
            let (locale, messages) = read(file)?;
            let known = locales.entry(locale.clone()).or_default();
            for (key, parts) in messages {
                if known.contains_key(&key) {
                    return Err(Error::DuplicateKey { locale, key });
                }
                known.insert(key, parts);
            }
        }
        if !locales.contains_key(&reference) {
            return Err(Error::MissingReference(reference));
        }
        Ok(Self { reference, locales })
    }

    /// Langues disponibles, en ordre alphabétique.
    pub fn languages(&self) -> impl Iterator<Item = &str> {
        self.locales.keys().map(String::as_str)
    }

    /// Meilleure langue disponible pour une demande comme `de-AT` ou `fr_FR.UTF-8` :
    /// la langue exacte, puis sa langue parente, puis la référence.
    pub fn choose(&self, requested: &str) -> &str {
        let requested = normalize(requested);
        fallbacks(&requested)
            .find_map(|tag| self.locales.get_key_value(tag))
            .map_or(self.reference.as_str(), |(locale, _)| locale.as_str())
    }

    /// Texte d'une clé, avec ses paramètres. Un texte absent est cherché dans la
    /// langue parente puis la référence. Une clé inconnue s'affiche telle quelle,
    /// un paramètre non fourni reste entre accolades.
    pub fn text(&self, language: &str, key: &str, arguments: &[(&str, &dyn Display)]) -> String {
        let language = normalize(language);
        let Some(parts) = fallbacks(&language)
            .chain([self.reference.as_str()])
            .find_map(|tag| self.locales.get(tag)?.get(key))
        else {
            return key.to_owned();
        };
        let mut text = String::new();
        for part in parts {
            match part {
                Part::Literal(literal) => text.push_str(literal),
                Part::Argument(name) => match arguments.iter().find(|(known, _)| known == name) {
                    Some((_, value)) => text.push_str(&value.to_string()),
                    None => text.push_str(&format!("{{{name}}}")),
                },
            }
        }
        text
    }

    /// Compare chaque langue à la référence. À appeler dans un test de l’application.
    /// Une variante régionale (`de-AT`) peut ne contenir que ses différences.
    pub fn problems(&self) -> Vec<Problem> {
        let Some(reference) = self.locales.get(&self.reference) else {
            return Vec::new();
        };
        let mut problems = Vec::new();
        for (locale, messages) in self
            .locales
            .iter()
            .filter(|(locale, _)| **locale != self.reference)
        {
            let has_parent = fallbacks(locale)
                .skip(1)
                .any(|tag| self.locales.contains_key(tag));
            for (key, parts) in reference {
                let (locale, key) = (locale.clone(), key.clone());
                match messages.get(&key) {
                    None if !has_parent => problems.push(Problem::Missing { locale, key }),
                    Some(found) if arguments(found) != arguments(parts) => {
                        problems.push(Problem::Placeholders { locale, key });
                    }
                    _ => {}
                }
            }
            for key in messages.keys().filter(|key| !reference.contains_key(*key)) {
                problems.push(Problem::Unknown {
                    locale: locale.clone(),
                    key: key.clone(),
                });
            }
        }
        problems.sort();
        problems
    }
}

/// Langue demandée par l'utilisateur, à donner à [`Translations::choose`] :
/// l'option `--lang`, puis `LC_ALL`, `LC_MESSAGES` et `LANG`. Vide sans indication.
///
/// ```
/// let arguments = ["program", "--lang", "es"].map(String::from);
/// let language = sim_localization::requested_language(arguments, |name| std::env::var(name).ok());
/// assert_eq!(language, "es");
/// ```
pub fn requested_language(
    arguments: impl IntoIterator<Item = String>,
    variable: impl Fn(&str) -> Option<String>,
) -> String {
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if argument == "--" {
            break;
        }
        if argument == "--lang" {
            return arguments.next().unwrap_or_default();
        }
        if let Some(language) = argument.strip_prefix("--lang=") {
            return language.to_owned();
        }
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(variable)
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

/// `fr_FR.UTF-8` devient `fr-fr`.
fn normalize(tag: &str) -> String {
    let end = tag.find(['.', '@']).unwrap_or(tag.len());
    tag[..end].trim().replace('_', "-").to_ascii_lowercase()
}

/// `zh-hant-tw`, puis `zh-hant`, puis `zh`.
fn fallbacks(tag: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(tag), |tag| tag.rsplit_once('-').map(|(parent, _)| parent))
}

fn read(file: &str) -> Result<(String, Messages), Error> {
    let mut table: toml::Table = file
        .parse()
        .map_err(|error: toml::de::Error| Error::Syntax(error.to_string()))?;
    let field = |name: &str| Error::Field(name.to_owned());
    let version = table
        .remove("schema_version")
        .and_then(|value| value.as_integer())
        .ok_or_else(|| field("schema_version"))?;
    if version != SCHEMA_VERSION {
        return Err(Error::Version(version));
    }
    let locale = match table.remove("locale") {
        Some(toml::Value::String(tag)) if !normalize(&tag).is_empty() => normalize(&tag),
        _ => return Err(field("locale")),
    };
    let Some(toml::Value::Table(entries)) = table.remove("messages") else {
        return Err(field("messages"));
    };
    if let Some(name) = table.keys().next() {
        return Err(field(name));
    }
    let mut messages = Messages::new();
    for (key, value) in entries {
        // Sans guillemets, TOML lit `a.b = "…"` comme une table imbriquée.
        let toml::Value::String(text) = value else {
            return Err(Error::Field(format!("messages.{key}")));
        };
        let Some(parts) = parse(&text) else {
            return Err(Error::Placeholder { locale, key });
        };
        messages.insert(key, parts);
    }
    Ok((locale, messages))
}

/// Découpe `Reste : {count}`. `{{` et `}}` donnent des accolades simples.
fn parse(text: &str) -> Option<Vec<Part>> {
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut rest = text.chars().peekable();
    while let Some(character) = rest.next() {
        match character {
            '{' | '}' if rest.peek() == Some(&character) => {
                rest.next();
                literal.push(character);
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match rest.next()? {
                        '}' => break,
                        letter if letter.is_ascii_alphanumeric() || letter == '_' => name.push(letter),
                        _ => return None,
                    }
                }
                if name.is_empty() {
                    return None;
                }
                parts.push(Part::Literal(std::mem::take(&mut literal)));
                parts.push(Part::Argument(name));
            }
            '}' => return None,
            other => literal.push(other),
        }
    }
    parts.push(Part::Literal(literal));
    Some(parts)
}

fn arguments(parts: &[Part]) -> BTreeSet<&str> {
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Argument(name) => Some(name.as_str()),
            Part::Literal(_) => None,
        })
        .collect()
}

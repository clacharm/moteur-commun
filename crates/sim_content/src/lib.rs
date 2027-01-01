//! Contenus décrits dans des fichiers TOML, vérifiés avant toute simulation.
//!
//! ```
//! use sim_content::Catalog;
//! let file = r#"
//! schema_version = 1
//!
//! [[resources]]
//! id = "workshop:plank"
//! unit = "piece"
//! "#;
//! let catalog = Catalog::load([("resources.toml", file)]).unwrap();
//! let plank = catalog.resource_id("workshop:plank").unwrap();
//! assert_eq!(catalog.resource(plank).unwrap().unit, "piece");
//! ```

use std::collections::BTreeMap;
use std::fmt;

use sim_resources::ResourceId;
use sim_units::Mass;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

/// Version du format des fichiers de contenu.
pub const SCHEMA_VERSION: u64 = 1;

/// Ce que compte une unité de stock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    /// Des objets entiers.
    Count,
    /// Des multiples d'une masse fixe.
    Mass {
        /// Masse d'une unité de stock, jamais nulle.
        quantum: Mass,
    },
}

/// Définition immuable d'une ressource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Clé stable, de la forme `espace:nom`.
    pub key: String,
    /// Nom de l'unité, choisi par l'application.
    pub unit: String,
    /// Sens d'une unité de stock.
    pub measure: Measure,
}

impl Resource {
    /// Convertit une masse en unités de stock. Refuse un arrondi, ou une
    /// ressource qui se compte en objets.
    pub fn amount_of(&self, mass: Mass) -> Option<u64> {
        match self.measure {
            Measure::Count => None,
            Measure::Mass { quantum } => mass.in_quanta(quantum),
        }
    }
}

/// Erreur dans un fichier de contenu, avec sa position.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Diagnostic {
    /// Nom du fichier, tel que fourni au chargement.
    pub file: String,
    /// Ligne, à partir de 1.
    pub line: usize,
    /// Champ concerné, par exemple `resources[0].id`. Vide pour tout le fichier.
    pub path: String,
    /// Nature de l'erreur.
    pub problem: Problem,
}

/// Nature d'une erreur de contenu.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    /// Le document n'est pas du TOML valide.
    Syntax(String),
    /// Champ obligatoire absent.
    Missing,
    /// Champ inconnu, souvent une faute de frappe.
    Unknown,
    /// Valeur du mauvais type ou hors limites. Contient ce qui est attendu.
    Expected(&'static str),
    /// Clé déjà définie ailleurs.
    Duplicate {
        /// Fichier de la première définition.
        file: String,
        /// Ligne de la première définition.
        line: usize,
    },
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: ", self.file, self.line)?;
        if !self.path.is_empty() {
            write!(f, "{}: ", self.path)?;
        }
        match &self.problem {
            Problem::Syntax(detail) => write!(f, "invalid TOML: {detail}"),
            Problem::Missing => f.write_str("missing field"),
            Problem::Unknown => f.write_str("unknown field"),
            Problem::Expected(what) => write!(f, "expected {what}"),
            Problem::Duplicate { file, line } => write!(f, "already defined in {file}:{line}"),
        }
    }
}

/// Définitions vérifiées. Les identifiants suivent l'ordre des clés : ils ne
/// dépendent ni du nom ni de l'ordre des fichiers. Ils changent si le contenu
/// change, donc une sauvegarde doit garder les clés.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    resources: Vec<Resource>,
}

impl Catalog {
    /// Lit et vérifie des documents déjà chargés en mémoire, avec leur nom.
    ///
    /// # Errors
    /// Renvoie toutes les erreurs trouvées, triées par fichier puis par ligne.
    pub fn load<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Self, Vec<Diagnostic>> {
        let mut problems = Vec::new();
        let mut found: BTreeMap<String, Vec<(String, usize, Resource)>> = BTreeMap::new();
        for (file, text) in files {
            let mut reader = Reader {
                file,
                text,
                problems: &mut problems,
            };
            for (line, resource) in reader.document() {
                found
                    .entry(resource.key.clone())
                    .or_default()
                    .push((file.to_owned(), line, resource));
            }
        }
        let mut resources = Vec::new();
        for mut definitions in found.into_values() {
            definitions.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
            let mut definitions = definitions.into_iter();
            let Some((file, line, resource)) = definitions.next() else {
                continue;
            };
            problems.extend(definitions.map(|(other, at, _)| Diagnostic {
                file: other,
                line: at,
                path: resource.key.clone(),
                problem: Problem::Duplicate {
                    file: file.clone(),
                    line,
                },
            }));
            resources.push(resource);
        }
        if problems.is_empty() {
            Ok(Self { resources })
        } else {
            problems.sort();
            Err(problems)
        }
    }

    /// Identifiant d'une ressource pour les stocks.
    pub fn resource_id(&self, key: &str) -> Option<ResourceId> {
        let index = self
            .resources
            .binary_search_by(|resource| resource.key.as_str().cmp(key))
            .ok()?;
        u64::try_from(index).ok().map(ResourceId)
    }

    /// Définition d'une ressource.
    pub fn resource(&self, id: ResourceId) -> Option<&Resource> {
        self.resources.get(usize::try_from(id.0).ok()?)
    }

    /// Toutes les ressources, dans l'ordre de leurs clés.
    pub fn resources(&self) -> impl Iterator<Item = &Resource> {
        self.resources.iter()
    }
}

struct Reader<'a> {
    file: &'a str,
    text: &'a str,
    problems: &'a mut Vec<Diagnostic>,
}

impl Reader<'_> {
    fn report(&mut self, at: usize, path: &str, problem: Problem) {
        let line = self.line(at);
        self.problems.push(Diagnostic {
            file: self.file.to_owned(),
            line,
            path: path.to_owned(),
            problem,
        });
    }

    fn line(&self, at: usize) -> usize {
        1 + self
            .text
            .as_bytes()
            .iter()
            .take(at)
            .filter(|byte| **byte == b'\n')
            .count()
    }

    fn document(&mut self) -> Vec<(usize, Resource)> {
        let root = match DeTable::parse(self.text) {
            Ok(root) => root,
            Err(error) => {
                let at = error.span().map_or(0, |span| span.start);
                self.report(at, "", Problem::Syntax(error.message().to_owned()));
                return Vec::new();
            }
        };
        let root = root.get_ref();
        // Un autre format peut avoir d'autres champs : ne pas juger la suite.
        match self.field(root, 0, "", "schema_version") {
            Some(version) if integer(version) != Some(SCHEMA_VERSION) => {
                self.report(
                    version.span().start,
                    "schema_version",
                    Problem::Expected("the supported version, 1"),
                );
                return Vec::new();
            }
            _ => {}
        }
        self.only(root, "", &["schema_version", "resources"]);
        let Some(list) = root.get("resources") else {
            return Vec::new();
        };
        let DeValue::Array(items) = list.get_ref() else {
            self.report(
                list.span().start,
                "resources",
                Problem::Expected("a list of tables"),
            );
            return Vec::new();
        };
        let mut resources = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let path = format!("resources[{index}]");
            let at = item.span().start;
            let DeValue::Table(table) = item.get_ref() else {
                self.report(at, &path, Problem::Expected("a table"));
                continue;
            };
            if let Some(resource) = self.resource(table, at, &path) {
                resources.push((self.line(at), resource));
            }
        }
        resources
    }

    fn resource(&mut self, table: &DeTable<'_>, at: usize, path: &str) -> Option<Resource> {
        self.only(table, path, &["id", "unit", "quantum_mg"]);
        let key = self.text(table, at, path, "id", is_key, "a key such as \"workshop:plank\"");
        let unit = self.text(table, at, path, "unit", is_name, "a name such as \"piece\"");
        let measure = match table.get("quantum_mg") {
            None => Some(Measure::Count),
            Some(value) => match integer(value) {
                Some(milligrams) if milligrams > 0 => Some(Measure::Mass {
                    quantum: Mass::from_milligrams(milligrams),
                }),
                _ => {
                    let path = format!("{path}.quantum_mg");
                    self.report(
                        value.span().start,
                        &path,
                        Problem::Expected("a whole number, 1 or more"),
                    );
                    None
                }
            },
        };
        Some(Resource {
            key: key?,
            unit: unit?,
            measure: measure?,
        })
    }

    fn field<'t, 'i>(
        &mut self,
        table: &'t DeTable<'i>,
        at: usize,
        path: &str,
        name: &str,
    ) -> Option<&'t Spanned<DeValue<'i>>> {
        let value = table.get(name);
        if value.is_none() {
            self.report(at, &join(path, name), Problem::Missing);
        }
        value
    }

    fn text(
        &mut self,
        table: &DeTable<'_>,
        at: usize,
        path: &str,
        name: &str,
        valid: fn(&str) -> bool,
        expected: &'static str,
    ) -> Option<String> {
        let value = self.field(table, at, path, name)?;
        match value.get_ref() {
            DeValue::String(text) if valid(text) => Some(text.to_string()),
            _ => {
                self.report(value.span().start, &join(path, name), Problem::Expected(expected));
                None
            }
        }
    }

    fn only(&mut self, table: &DeTable<'_>, path: &str, known: &[&str]) {
        for name in table.keys() {
            if !known.contains(&name.get_ref().as_ref()) {
                self.report(name.span().start, &join(path, name.get_ref()), Problem::Unknown);
            }
        }
    }
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

fn integer(value: &Spanned<DeValue<'_>>) -> Option<u64> {
    let DeValue::Integer(number) = value.get_ref() else {
        return None;
    };
    u64::from_str_radix(number.as_str(), number.radix()).ok()
}

/// Minuscules ASCII, chiffres et tirets bas, en commençant par une lettre.
fn is_name(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_lowercase())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn is_key(text: &str) -> bool {
    text.split_once(':')
        .is_some_and(|(space, name)| is_name(space) && is_name(name))
}

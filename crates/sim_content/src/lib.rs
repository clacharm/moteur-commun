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

use sim_core::SimDuration;
use sim_industry::Recipe;
use sim_resources::ResourceId;
use sim_units::{Mass, Power};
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
    /// Aucune ressource ne porte cette clé.
    UnknownResource(String),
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
            Problem::UnknownResource(key) => write!(f, "no resource is called \"{key}\""),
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
    recipes: BTreeMap<String, Recipe>,
}

impl Catalog {
    /// Lit et vérifie des documents déjà chargés en mémoire, avec leur nom.
    ///
    /// # Errors
    /// Renvoie toutes les erreurs trouvées, triées par fichier puis par ligne.
    pub fn load<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Self, Vec<Diagnostic>> {
        let mut problems = Vec::new();
        let (mut resources, mut recipes) = (Vec::new(), Vec::new());
        for (file, text) in files {
            let mut reader = Reader {
                file,
                text,
                problems: &mut problems,
            };
            reader.document(&mut resources, &mut recipes);
        }
        let resources = unique(resources, &mut problems);
        let mut catalog = Self {
            resources: resources.into_iter().map(|found| found.value).collect(),
            recipes: BTreeMap::new(),
        };
        for Found { file, key, value, .. } in unique(recipes, &mut problems) {
            let mut resolve = |amounts: Vec<Amount>| -> Vec<(ResourceId, u64)> {
                let mut resolved = Vec::new();
                for amount in amounts {
                    match catalog.resource_id(&amount.resource) {
                        Some(id) => resolved.push((id, amount.quantity)),
                        None => problems.push(Diagnostic {
                            file: file.clone(),
                            line: amount.line,
                            path: amount.path,
                            problem: Problem::UnknownResource(amount.resource),
                        }),
                    }
                }
                resolved
            };
            let recipe = Recipe {
                inputs: resolve(value.inputs),
                outputs: resolve(value.outputs),
                duration: value.duration,
                power: value.power,
            };
            catalog.recipes.insert(key, recipe);
        }
        if problems.is_empty() {
            Ok(catalog)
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

    /// Recette prête pour une machine.
    pub fn recipe(&self, key: &str) -> Option<&Recipe> {
        self.recipes.get(key)
    }

    /// Toutes les recettes, dans l'ordre de leurs clés.
    pub fn recipes(&self) -> impl Iterator<Item = (&str, &Recipe)> {
        self.recipes.iter().map(|(key, recipe)| (key.as_str(), recipe))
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

/// Élément lu, avec son fichier et sa ligne.
struct Found<T> {
    file: String,
    line: usize,
    key: String,
    value: T,
}

/// Recette dont les ressources ne sont pas encore cherchées.
struct Draft {
    inputs: Vec<Amount>,
    outputs: Vec<Amount>,
    duration: SimDuration,
    power: Power,
}

struct Amount {
    line: usize,
    path: String,
    resource: String,
    quantity: u64,
}

/// Garde la première définition de chaque clé et signale les autres.
fn unique<T>(mut found: Vec<Found<T>>, problems: &mut Vec<Diagnostic>) -> Vec<Found<T>> {
    found.sort_by(|a, b| (&a.key, &a.file, a.line).cmp(&(&b.key, &b.file, b.line)));
    let mut kept: Vec<Found<T>> = Vec::new();
    for item in found {
        match kept.last() {
            Some(first) if first.key == item.key => problems.push(Diagnostic {
                file: item.file,
                line: item.line,
                path: item.key,
                problem: Problem::Duplicate {
                    file: first.file.clone(),
                    line: first.line,
                },
            }),
            _ => kept.push(item),
        }
    }
    kept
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

    fn document(&mut self, resources: &mut Vec<Found<Resource>>, recipes: &mut Vec<Found<Draft>>) {
        let root = match DeTable::parse(self.text) {
            Ok(root) => root,
            Err(error) => {
                let at = error.span().map_or(0, |span| span.start);
                self.report(at, "", Problem::Syntax(error.message().to_owned()));
                return;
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
                return;
            }
            _ => {}
        }
        self.only(root, "", &["schema_version", "resources", "recipes"]);
        for (at, path, table) in self.tables(root, "", "resources") {
            if let Some(value) = self.resource(table, at, &path) {
                resources.push(self.found(at, value.key.clone(), value));
            }
        }
        for (at, path, table) in self.tables(root, "", "recipes") {
            if let Some((key, value)) = self.recipe(table, at, &path) {
                recipes.push(self.found(at, key, value));
            }
        }
    }

    fn found<T>(&self, at: usize, key: String, value: T) -> Found<T> {
        Found {
            file: self.file.to_owned(),
            line: self.line(at),
            key,
            value,
        }
    }

    /// Tables d'une liste facultative, avec leur position et leur chemin.
    fn tables<'t, 'i>(
        &mut self,
        parent: &'t DeTable<'i>,
        path: &str,
        name: &str,
    ) -> Vec<(usize, String, &'t DeTable<'i>)> {
        let path = join(path, name);
        let Some(list) = parent.get(name) else {
            return Vec::new();
        };
        let DeValue::Array(items) = list.get_ref() else {
            self.report(list.span().start, &path, Problem::Expected("a list of tables"));
            return Vec::new();
        };
        let mut tables = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let (at, path) = (item.span().start, format!("{path}[{index}]"));
            match item.get_ref() {
                DeValue::Table(table) => tables.push((at, path, table)),
                _ => self.report(at, &path, Problem::Expected("a table")),
            }
        }
        tables
    }

    fn recipe(&mut self, table: &DeTable<'_>, at: usize, path: &str) -> Option<(String, Draft)> {
        self.only(
            table,
            path,
            &["id", "duration_seconds", "power_w", "inputs", "outputs"],
        );
        let key = self.text(table, at, path, "id", is_key, "a key such as \"workshop:plank\"");
        let duration = self.number(table, at, path, "duration_seconds", SimDuration::from_secs);
        let power = match table.get("power_w") {
            None => Some(Power::default()),
            Some(_) => self.number(table, at, path, "power_w", Power::from_watts),
        };
        let inputs = self.amounts(table, path, "inputs");
        let outputs = self.amounts(table, path, "outputs");
        if !table.contains_key("inputs") && !table.contains_key("outputs") {
            self.report(at, &join(path, "outputs"), Problem::Missing);
        }
        let draft = Draft {
            inputs,
            outputs,
            duration: duration?,
            power: power?,
        };
        Some((key?, draft))
    }

    fn amounts(&mut self, table: &DeTable<'_>, path: &str, name: &str) -> Vec<Amount> {
        let mut amounts = Vec::new();
        for (at, path, item) in self.tables(table, path, name) {
            self.only(item, &path, &["resource", "quantity"]);
            let resource = self.text(
                item,
                at,
                &path,
                "resource",
                is_key,
                "a key such as \"workshop:plank\"",
            );
            let quantity = self.number(item, at, &path, "quantity", |value| (value > 0).then_some(value));
            if let (Some(resource), Some(quantity)) = (resource, quantity) {
                amounts.push(Amount {
                    line: self.line(at),
                    path: join(&path, "resource"),
                    resource,
                    quantity,
                });
            }
        }
        amounts
    }

    /// Nombre entier obligatoire, accepté par une conversion.
    fn number<T>(
        &mut self,
        table: &DeTable<'_>,
        at: usize,
        path: &str,
        name: &str,
        convert: impl Fn(u64) -> Option<T>,
    ) -> Option<T> {
        let value = self.field(table, at, path, name)?;
        let number = integer(value).and_then(convert);
        if number.is_none() {
            self.report(
                value.span().start,
                &join(path, name),
                Problem::Expected("a whole number within limits"),
            );
        }
        number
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

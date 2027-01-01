//! Lecture d'un fichier TOML avec des erreurs localisées.
//!
//! Destiné aux bibliothèques qui ajoutent un format, comme `sim_scenario`.

use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::{Diagnostic, Problem, SCHEMA_VERSION};

/// Un fichier en cours de lecture. Chaque erreur est ajoutée à la liste commune.
#[derive(Debug)]
pub struct Reader<'a> {
    file: &'a str,
    text: &'a str,
    problems: &'a mut Vec<Diagnostic>,
}

impl<'a> Reader<'a> {
    /// Prépare la lecture d'un texte, avec son nom pour les diagnostics.
    pub fn new(file: &'a str, text: &'a str, problems: &'a mut Vec<Diagnostic>) -> Self {
        Self { file, text, problems }
    }

    /// Nom du fichier.
    pub fn file(&self) -> &str {
        self.file
    }

    /// Lit le document et vérifie sa version.
    pub fn root(&mut self) -> Option<DeTable<'a>> {
        let root = match DeTable::parse(self.text) {
            Ok(root) => root.into_inner(),
            Err(error) => {
                let at = error.span().map_or(0, |span| span.start);
                self.report(at, "", Problem::Syntax(error.message().to_owned()));
                return None;
            }
        };
        // Un autre format peut avoir d'autres champs : ne pas juger la suite.
        match self.field(&root, 0, "", "schema_version") {
            Some(version) if integer(version) != Some(SCHEMA_VERSION) => {
                self.report(
                    version.span().start,
                    "schema_version",
                    Problem::Expected("the supported version, 1"),
                );
                None
            }
            _ => Some(root),
        }
    }

    /// Ajoute une erreur à une position du texte.
    pub fn report(&mut self, at: usize, path: &str, problem: Problem) {
        let line = self.line(at);
        self.problems.push(Diagnostic {
            file: self.file.to_owned(),
            line,
            path: path.to_owned(),
            problem,
        });
    }

    /// Ligne d'une position, à partir de 1.
    pub fn line(&self, at: usize) -> usize {
        1 + self
            .text
            .as_bytes()
            .iter()
            .take(at)
            .filter(|byte| **byte == b'\n')
            .count()
    }

    /// Tables d'une liste facultative, avec leur position et leur chemin, par exemple
    /// `dock[0]`. Pour une liste obligatoire, appeler d'abord [`Reader::field`].
    pub fn tables<'t, 'i>(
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

    /// Nombre entier obligatoire, accepté par une conversion.
    pub fn number<T>(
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

    /// Liste obligatoire de `N` nombres entiers, négatifs compris, par exemple une position.
    ///
    /// `expected` décrit la liste dans l'erreur, comme pour [`Reader::text`].
    pub fn integers<const N: usize>(
        &mut self,
        table: &DeTable<'_>,
        at: usize,
        path: &str,
        name: &str,
        expected: &'static str,
    ) -> Option<[i64; N]> {
        let value = self.field(table, at, path, name)?;
        let numbers = value.get_ref().as_array().and_then(|items| {
            let numbers: Option<Vec<_>> = items.iter().map(signed).collect();
            numbers?.try_into().ok()
        });
        if numbers.is_none() {
            self.report(value.span().start, &join(path, name), Problem::Expected(expected));
        }
        numbers
    }

    /// Champ obligatoire.
    pub fn field<'t, 'i>(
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

    /// Texte obligatoire, accepté par un contrôle.
    pub fn text(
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

    /// Signale les champs absents de la liste.
    pub fn only(&mut self, table: &DeTable<'_>, path: &str, known: &[&str]) {
        for name in table.keys() {
            if !known.contains(&name.get_ref().as_ref()) {
                self.report(name.span().start, &join(path, name.get_ref()), Problem::Unknown);
            }
        }
    }
}

/// Chemin d'un champ dans une table.
pub fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

/// Entier positif ou nul, quelle que soit sa base.
pub fn integer(value: &Spanned<DeValue<'_>>) -> Option<u64> {
    let DeValue::Integer(number) = value.get_ref() else {
        return None;
    };
    u64::from_str_radix(number.as_str(), number.radix()).ok()
}

/// Entier positif, nul ou négatif, quelle que soit sa base.
pub fn signed(value: &Spanned<DeValue<'_>>) -> Option<i64> {
    let DeValue::Integer(number) = value.get_ref() else {
        return None;
    };
    i64::from_str_radix(number.as_str(), number.radix()).ok()
}

/// Minuscules ASCII, chiffres et tirets bas, en commençant par une lettre.
pub fn is_name(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_lowercase())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Clé de la forme `espace:nom`.
pub fn is_key(text: &str) -> bool {
    text.split_once(':')
        .is_some_and(|(space, name)| is_name(space) && is_name(name))
}

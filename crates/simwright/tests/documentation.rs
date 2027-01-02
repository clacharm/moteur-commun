//! L'index de l'API et le guide restent fidèles au code.
//!
//! Pour régénérer l'index : `UPDATE_API=1 cargo test -p simwright --test documentation`.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

const CRATES: [&str; 10] = [
    "sim_engine",
    "sim_resources",
    "sim_industry",
    "sim_content",
    "sim_scenario",
    "sim_persistence",
    "sim_replay",
    "sim_units",
    "sim_localization",
    "sim_core",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Signatures publiques d'un fichier mis en forme par rustfmt, sans commentaires.
fn signatures(source: &str) -> String {
    let source = source.split("#[cfg(test)]").next().unwrap();
    let mut lines = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//") && !line.trim_start().starts_with("#["));
    let (mut output, mut owner, mut shown) = (String::new(), None, None);
    while let Some(line) = lines.next() {
        if line.starts_with("impl") {
            // Les méthodes d'un trait suivent le contrat du trait.
            owner = (!line.contains(" for ")).then(|| line.trim_end_matches(" {").to_owned());
            continue;
        }
        if line == "}" {
            owner = None;
        }
        let item = line.trim_start();
        if !item.starts_with("pub ") {
            continue;
        }
        let indent = &line[..line.len() - item.len()];
        if !indent.is_empty() {
            if owner.is_none() {
                continue;
            }
            if shown != owner {
                output += &format!("\n// {}\n", owner.as_deref().unwrap());
                shown.clone_from(&owner);
            }
        } else {
            output.push('\n');
        }
        let mut text = item.to_owned();
        let is_type = item.starts_with("pub enum") || item.starts_with("pub struct");
        if item.starts_with("pub use") {
            text.clear();
        } else if item.starts_with("pub const") && !item.contains("fn ") {
            text = item.split(" =").next().unwrap().to_owned();
        } else if is_type && item.ends_with('{') {
            let mut hidden = false;
            for field in lines.by_ref().take_while(|field| *field != "}") {
                if item.starts_with("pub enum") || field.trim_start().starts_with("pub ") {
                    text += &format!("\n{field}");
                } else {
                    hidden = true;
                }
            }
            text += if hidden {
                "\n    // private fields\n}"
            } else {
                "\n}"
            };
        } else if let Some((name, inner)) = item.split_once('(').filter(|_| is_type) {
            if !inner.starts_with("pub ") {
                text = format!("{name}(/* private */);");
            }
        } else {
            while !text.ends_with(['{', ';']) {
                text += &format!("\n{}", {
                    let next = lines.next().unwrap();
                    next.strip_prefix(indent).unwrap_or(next)
                });
            }
            text = text.trim_end_matches(" {").to_owned();
        }
        if !text.is_empty() {
            output += &format!("{text}\n");
        }
    }
    output.trim().to_owned()
}

/// Code d'une bibliothèque : la racine, puis ses modules publics avec leur nom.
fn sources(name: &str) -> Vec<(Option<String>, String)> {
    let folder = root().join(format!("crates/{name}/src"));
    let read = |module: &str| fs::read_to_string(folder.join(format!("{module}.rs"))).unwrap();
    let mut source = read("lib");
    // Un module privé dont les types sont réexportés fait partie de la racine.
    let private = source
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'));
    let shared: Vec<_> = private
        .filter(|module| source.contains(&format!("pub use {module}::")))
        .map(read)
        .collect();
    if !shared.is_empty() {
        source = source.split("#[cfg(test)]").next().unwrap().to_owned() + &shared.join("\n");
    }
    let modules: Vec<_> = source
        .lines()
        .filter_map(|line| line.strip_prefix("pub mod ")?.strip_suffix(';'))
        .map(|module| (Some(module.to_owned()), read(module)))
        .collect();
    [(None, source)].into_iter().chain(modules).collect()
}

fn index() -> String {
    let mut text = "# Public API\n\nGenerated from the code. Do not edit: run `UPDATE_API=1 cargo test -p simwright --test documentation`.\n\nFor explanations and examples, read [USING.md](USING.md).\n".to_owned();
    for name in CRATES {
        let path = match name.trim_start_matches("sim_") {
            "core" => "`sim_core` (internal; its dates and durations are available in `simwright::engine`)"
                .to_owned(),
            module => format!("`simwright::{module}`"),
        };
        for (module, source) in sources(name) {
            let title = module.map_or_else(
                || format!("## {path}"),
                |module| format!("### `simwright::{}::{module}`", name.trim_start_matches("sim_")),
            );
            text += &format!("\n{title}\n\n```rust\n{}\n```\n", signatures(&source));
        }
    }
    text
}

#[test]
fn api_index_matches_the_code() {
    let path = root().join("docs/API.md");
    let expected = index();
    if std::env::var_os("UPDATE_API").is_some() {
        fs::write(&path, &expected).unwrap();
    }
    let found = fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        found == expected,
        "docs/API.md is out of date: run UPDATE_API=1 cargo test -p simwright --test documentation"
    );
}

#[test]
fn every_library_is_indexed() {
    let mut folders: Vec<_> = fs::read_dir(root().join("crates"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().join("src/lib.rs").exists())
        .map(|entry| entry.file_name().into_string().unwrap())
        .filter(|name| name != "simwright")
        .collect();
    folders.sort();
    let mut known = CRATES.map(str::to_owned);
    known.sort();
    assert_eq!(folders, known);
}

/// Une nouvelle fonction doit être expliquée, pas seulement indexée.
#[test]
fn guide_names_every_public_operation() {
    let guide = fs::read_to_string(root().join("docs/USING.md")).unwrap();
    let words: Vec<_> = guide
        .split(|letter: char| !letter.is_alphanumeric() && letter != '_')
        .collect();
    for name in [
        "sim_engine",
        "sim_resources",
        "sim_content",
        "sim_scenario",
        "sim_persistence",
        "sim_replay",
    ] {
        for (_, source) in sources(name) {
            for line in signatures(&source).lines() {
                let Some(operation) = line.strip_prefix("pub fn ") else {
                    continue;
                };
                let operation = operation.split(['(', '<']).next().unwrap();
                assert!(
                    words.contains(&operation),
                    "USING.md does not mention {name}: {operation}"
                );
            }
        }
    }
}

#[test]
fn signatures_hide_what_is_private() {
    let source = "pub struct A(u64);\npub struct B {\n    /// Doc.\n    pub x: u8,\n    y: u8,\n}\nimpl B {\n    pub fn get(\n        &self,\n    ) -> u8 {\n        1\n    }\n    fn hidden() {}\n}\nimpl Clone for B {\n}\nfn secret() {}\n";
    assert_eq!(
        signatures(source),
        "pub struct A(/* private */);\n\npub struct B {\n    pub x: u8,\n    // private fields\n}\n\n// impl B\npub fn get(\n    &self,\n) -> u8"
    );
}

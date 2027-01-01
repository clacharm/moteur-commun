//! Lecture, repli et contrôle des fichiers de langue.
#![allow(clippy::unwrap_used)]

use sim_localization::{Error, Problem, Translations, requested_language};

fn file(locale: &str, messages: &str) -> String {
    format!("schema_version = 1\nlocale = \"{locale}\"\n[messages]\n{messages}")
}

fn load(files: &[String]) -> Result<Translations, Error> {
    Translations::new("en", files.iter().map(String::as_str))
}

#[test]
fn language_choice_falls_back_to_parent_then_reference() {
    let texts = load(&[file("en", ""), file("de", ""), file("pt-BR", "")]).unwrap();
    for (requested, expected) in [
        ("de", "de"),
        ("de_AT.UTF-8", "de"),
        ("DE-ch@euro", "de"),
        ("pt_BR", "pt-br"),
        ("pt", "en"),
        ("es", "en"),
        ("C", "en"),
        ("", "en"),
    ] {
        assert_eq!(texts.choose(requested), expected, "{requested}");
    }
    assert_eq!(texts.languages().collect::<Vec<_>>(), ["de", "en", "pt-br"]);
}

#[test]
fn missing_text_falls_back_and_unknown_key_is_shown() {
    let texts = load(&[
        file("en", "a = \"A\"\nb = \"B\"\nc = \"C\""),
        file("de", "a = \"A-de\"\nb = \"B-de\""),
        file("de-AT", "a = \"A-at\""),
    ])
    .unwrap();
    assert_eq!(texts.text("de-AT", "a", &[]), "A-at");
    assert_eq!(texts.text("de-AT", "b", &[]), "B-de");
    assert_eq!(texts.text("de-AT", "c", &[]), "C");
    assert_eq!(texts.text("de", "nowhere", &[]), "nowhere");
}

#[test]
fn placeholders_can_move_and_braces_can_be_escaped() {
    let texts = load(&[
        file("en", "a = \"{x} then {y} {{z}}\""),
        file("fr", "a = \"{y} après {x}\""),
    ])
    .unwrap();
    assert_eq!(
        texts.text("en", "a", &[("x", &1), ("y", &"two")]),
        "1 then two {z}"
    );
    assert_eq!(texts.text("fr", "a", &[("x", &1), ("y", &2)]), "2 après 1");
    assert_eq!(texts.text("fr", "a", &[("x", &1)]), "{y} après 1");
}

#[test]
fn problems_name_every_gap() {
    let texts = load(&[
        file("en", "a = \"{x}\"\nb = \"B\""),
        file("es", "a = \"{z}\"\nextra = \"?\""),
        file("es-MX", "b = \"B-mx\""),
    ])
    .unwrap();
    let (locale, key) = (|| "es".to_owned(), str::to_owned);
    assert_eq!(
        texts.problems(),
        [
            Problem::Missing {
                locale: locale(),
                key: key("b")
            },
            Problem::Unknown {
                locale: locale(),
                key: key("extra")
            },
            Problem::Placeholders {
                locale: locale(),
                key: key("a")
            },
        ]
    );
    assert!(
        texts
            .problems()
            .iter()
            .all(|problem| problem.to_string().starts_with("es: "))
    );
}

#[test]
fn files_of_one_language_complete_each_other() {
    let texts = load(&[file("en", "a = \"A\""), file("en", "b = \"B\"")]).unwrap();
    assert_eq!(texts.text("en", "b", &[]), "B");
    assert!(matches!(
        load(&[file("en", "a = \"A\""), file("en", "a = \"A\"")]),
        Err(Error::DuplicateKey { .. })
    ));
}

#[test]
fn invalid_files_are_refused() {
    let good = file("en", "");
    for (bad, expected) in [
        ("= 1".to_owned(), "invalid TOML"),
        (
            good.replace("schema_version = 1", "schema_version = 2"),
            "schema_version: 2",
        ),
        (good.replace("schema_version = 1\n", ""), "schema_version"),
        (good.replace("\"en\"", "\"\""), "locale"),
        (good.replace("[messages]", "[texts]"), "messages"),
        (format!("typo = 1\n{good}"), "typo"),
        (file("en", "a.b = \"unquoted key\""), "messages.a"),
        (file("en", "a = \"{open\""), "placeholder"),
        (file("en", "a = \"close}\""), "placeholder"),
        (file("en", "a = \"{}\""), "placeholder"),
        (file("en", "a = \"{two words}\""), "placeholder"),
        (file("fr", ""), "reference"),
    ] {
        let message = load(std::slice::from_ref(&bad)).unwrap_err().to_string();
        assert!(message.contains(expected), "{bad} => {message}");
    }
}

#[test]
fn option_wins_over_environment() {
    let ask = |arguments: &[&str], environment: &[(&str, &str)]| {
        requested_language(arguments.iter().map(|text| (*text).to_owned()), |name| {
            environment
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| (*value).to_owned())
        })
    };
    let french = [("LC_ALL", ""), ("LANG", "fr_FR.UTF-8")];
    assert_eq!(ask(&["program", "--lang", "de"], &french), "de");
    assert_eq!(ask(&["program", "--lang=de", "3"], &french), "de");
    assert_eq!(ask(&["program", "--", "--lang", "de"], &french), "fr_FR.UTF-8");
    assert_eq!(ask(&["program", "--lang"], &french), "");
    assert_eq!(ask(&[], &[("LC_ALL", "es"), ("LANG", "fr")]), "es");
    assert_eq!(ask(&[], &[]), "");
}

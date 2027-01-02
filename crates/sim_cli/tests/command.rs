//! Le programme, lancé dans des processus séparés.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use simwright::localization::Translations;

const CONTENT: &str = "examples/workshop/content.toml";
const SCENARIO: &str = "examples/workshop/scenario.toml";

/// Dossier propre à un test, effacé à la fin.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("simwright-cli-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }

    fn write(&self, name: &str, text: &str) -> String {
        std::fs::write(self.0.join(name), text).unwrap();
        self.file(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap()
}

/// Réussite, sortie et erreurs.
fn run(arguments: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_simwright"))
        .current_dir(root())
        .env("LC_ALL", "fr_FR.UTF-8")
        .args(arguments)
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap().replace("\r\n", "\n");
    (output.status.success(), text(output.stdout), text(output.stderr))
}

#[test]
fn a_run_shows_the_reference_state() {
    let (success, output, errors) = run(&["run", SCENARIO, "--content", CONTENT, "--until", "155"]);
    assert!(success, "{errors}");
    assert_eq!(
        output,
        "Date : 155 s\nÉnergie : 155000 J\n\nStocks\n  workshop:shelf, workshop:product : 15 sur 50, dont 0 réservés\n  workshop:yard, workshop:wood : 70 sur 1000, dont 2 réservés\n\nMachines\n  workshop:saw : cycle en cours, fin à 160 s\n"
    );
    let (_, output, _) = run(&[
        "run",
        SCENARIO,
        "--content",
        CONTENT,
        "--until",
        "500",
        "--lang",
        "en",
    ]);
    assert!(
        output.ends_with("workshop:saw: blocked, not enough stock\n"),
        "{output}"
    );
}

#[test]
fn another_process_resumes_exactly() {
    let folder = Folder::new("resume");
    let (middle, end, direct) = (
        folder.file("155.toml"),
        folder.file("500.toml"),
        folder.file("d.toml"),
    );
    let common = ["--content", CONTENT, "--events", "--until"];
    let call = |first: [&str; 2], until: &str, target: &str| {
        let arguments = [&first[..], &common, &[until, "--save", target]].concat();
        let (success, output, errors) = run(&arguments);
        assert!(success, "{errors}");
        output
    };
    let before = call(["run", SCENARIO], "155", &middle);
    let after = call(["resume", &middle], "500", &end);
    let whole = call(["run", SCENARIO], "500", &direct);
    assert_eq!(std::fs::read(&end).unwrap(), std::fs::read(&direct).unwrap());
    let events = |output: &str| output.split("Date :").next().unwrap().to_owned();
    assert_eq!(events(&before) + &events(&after), events(&whole));
    assert!(events(&after).starts_with("160 s, workshop:saw : fin d'un cycle\n"));

    let (success, shown, _) = run(&["show", &middle, "--content", CONTENT]);
    assert!(success);
    assert!(before.ends_with(&shown));
    // Une date déjà passée est refusée, et la sauvegarde ne change pas.
    let (success, _, errors) = run(&["resume", &middle, "--content", CONTENT, "--until", "100"]);
    assert!(!success);
    assert_eq!(errors, "cible antérieure au temps simulé\n");
}

#[test]
fn every_kind_of_event_is_written() {
    let folder = Folder::new("events");
    let commands = r#"
[[commands]]
at_seconds = 15
stop = "workshop:saw"
[[commands]]
at_seconds = 20
transfer = { resource = "workshop:product", quantity = 2, from = "workshop:shelf", to = "workshop:truck" }
[[commands]]
at_seconds = 21
transfer = { resource = "workshop:product", quantity = 2, from = "workshop:shelf", to = "workshop:truck" }
[[commands]]
at_seconds = 30
start = "workshop:saw"
[[inventories]]
id = "workshop:truck"
stocks = [{ resource = "workshop:product", capacity = 5 }]
"#;
    let text = read(SCENARIO).replace("power_limit_w = 1000", "energy_budget_j = 35000") + commands;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) = run(&[
        "run",
        &scenario,
        "--content",
        CONTENT,
        "--until",
        "60",
        "--events",
        "--lang",
        "en",
    ]);
    assert!(success, "{errors}");
    for line in [
        "0 s, workshop:saw: cycle started",
        "15 s, workshop:saw: stop requested",
        "20 s, workshop:saw: cycle finished",
        "20 s, transfer done",
        "21 s, request refused: not enough stock",
        "30 s, workshop:saw: switched on",
        "40 s, workshop:saw: blocked, not enough energy left for a full cycle",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

#[test]
fn changed_orders_are_written() {
    let folder = Folder::new("orders");
    let text = read(SCENARIO)
        + r#"[[commands]]
at_seconds = 1
priority = { machine = "workshop:saw", value = 4 }
[[commands]]
at_seconds = 2
cycles = { machine = "workshop:saw", value = 2 }
[[commands]]
at_seconds = 3
cycles = { machine = "workshop:saw" }
[[commands]]
at_seconds = 4
keep_inputs = { machine = "workshop:saw", value = true }
[[commands]]
at_seconds = 5
keep_inputs = { machine = "workshop:saw", value = false }
[[commands]]
at_seconds = 5
recipe = { machine = "workshop:saw", recipe = "workshop:make_product", from = "workshop:yard", to = "workshop:shelf" }
"#;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) =
        run(&["run", &scenario, "--content", CONTENT, "--until", "5", "--events"]);
    assert!(success, "{errors}");
    for line in [
        "1 s, workshop:saw : priorité 4",
        "2 s, workshop:saw : cycles restants fixés à 2",
        "3 s, workshop:saw : cycles sans fin",
        "4 s, workshop:saw : garde ses pièces en attendant",
        "5 s, workshop:saw : ne garde plus ses pièces",
        "5 s, workshop:saw : nouvelle recette",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

#[test]
fn a_battery_is_shown() {
    let folder = Folder::new("battery");
    let text = read(SCENARIO)
        + r#"battery = "workshop:pack"
[[batteries]]
id = "workshop:pack"
capacity_j = 15_000
[[commands]]
at_seconds = 12
recharge = { battery = "workshop:pack", power_w = 20 }
"#;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) = run(&[
        "run",
        &scenario,
        "--content",
        CONTENT,
        "--until",
        "22",
        "--events",
    ]);
    assert!(success, "{errors}");
    for line in [
        "10 s, workshop:saw : bloquée, batterie trop faible pour un cycle entier",
        "12 s, workshop:pack : recharge 20 W",
        "  workshop:pack : 5200 sur 15000 J, recharge 20 W",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

#[test]
fn maintenance_is_shown() {
    let folder = Folder::new("maintenance");
    let care = r#"maintenance = { limit = 1, recipe = "workshop:make_product", from = "workshop:yard", to = "workshop:shelf" }
[[commands]]
at_seconds = 15
maintain = "workshop:saw"
"#;
    let scenario = folder.write("s.toml", &(read(SCENARIO) + care));
    for (until, lines) in [
        (
            "12",
            [
                "10 s, workshop:saw : bloquée, usée, en attente d’un entretien",
                "  workshop:saw : 1 cycles sur 1 avant entretien",
            ],
        ),
        (
            "20",
            [
                "15 s, workshop:saw : entretien commencé",
                "  workshop:saw : entretien en cours, fin à 25 s",
            ],
        ),
        (
            "26",
            [
                "25 s, workshop:saw : entretien terminé",
                "  workshop:saw : 0 cycles sur 1 avant entretien",
            ],
        ),
    ] {
        let (success, output, errors) = run(&[
            "run",
            &scenario,
            "--content",
            CONTENT,
            "--until",
            until,
            "--events",
        ]);
        assert!(success, "{errors}");
        for line in lines {
            assert!(output.lines().any(|found| found == line), "{line}\n{output}");
        }
    }
}

#[test]
fn deliveries_are_written() {
    let folder = Folder::new("deliveries");
    let text = read(SCENARIO)
        + r#"[[sources]]
id = "workshop:supplier"
seed = 1
shortest_seconds = 7
longest_seconds = 7
to = "workshop:yard"
lots = [{ resource = "workshop:wood", least = 905, most = 905 }]
[[commands]]
at_seconds = 8
source = { source = "workshop:supplier", value = false }
[[commands]]
at_seconds = 9
source = { source = "workshop:supplier", value = true }
"#;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) =
        run(&["run", &scenario, "--content", CONTENT, "--until", "9", "--events"]);
    assert!(success, "{errors}");
    for line in [
        "7 s, workshop:supplier : 900 de workshop:wood livrés, 5 perdus",
        "8 s, workshop:supplier : arrivages arrêtés",
        "9 s, workshop:supplier : arrivages relancés",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

#[test]
fn a_shared_space_is_shown() {
    let folder = Folder::new("space");
    let text = read(SCENARIO)
        + "[[inventories]]\nid = \"workshop:hold\"\ncapacity = 20\nstocks = [{ resource = \"workshop:wood\", quantity = 5, unit_space = 2 }]\n";
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) = run(&["run", &scenario, "--content", CONTENT, "--until", "5"]);
    assert!(success, "{errors}");
    let expected =
        "  workshop:hold : 10 places prises sur 20\n  workshop:hold, workshop:wood : 5, dont 0 réservés\n";
    assert!(output.contains(expected), "{output}");
}

#[test]
fn stopped_and_finished_machines_are_described() {
    let folder = Folder::new("states");
    let text = read(SCENARIO) + "cycles = 1\n[[commands]]\nat_seconds = 50\nstop = \"workshop:saw\"\n";
    let scenario = folder.write("s.toml", &text);
    for (until, state) in [("20", "cycles terminés"), ("60", "arrêtée")] {
        let (_, output, _) = run(&["run", &scenario, "--content", CONTENT, "--until", until]);
        assert!(output.ends_with(&format!("workshop:saw : {state}\n")), "{output}");
    }
}

#[test]
fn check_reports_every_error_and_fails() {
    let (success, output, _) = run(&["check", SCENARIO, "--content", CONTENT]);
    assert!(success);
    assert_eq!(output, "Fichiers valides. Ressources : 2. Recettes : 1.\n");
    assert!(run(&["check", "--content", CONTENT]).0);

    let folder = Folder::new("check");
    let content = folder.write(
        "c.toml",
        &read(CONTENT).replace("duration_seconds = 10", "duration_seconds = 0"),
    );
    let (success, output, errors) = run(&["check", "--content", &content]);
    assert!(!success && output.is_empty());
    assert_eq!(
        errors,
        format!("{content}:14: recipes[0].duration_seconds: attendu : un nombre entier dans les limites\n")
    );
    let (_, _, errors) = run(&["check", "--content", &content, "--lang", "en"]);
    assert!(
        errors.ends_with("duration_seconds: expected a whole number within limits\n"),
        "{errors}"
    );
    let scenario = folder.write("s.toml", "schema_version = 1\ncolour = 1");
    let (success, _, errors) = run(&["check", &scenario, "--content", CONTENT]);
    assert!(!success);
    assert_eq!(errors.lines().count(), 2, "{errors}");
}

#[test]
fn unusable_files_are_explained() {
    let folder = Folder::new("files");
    let (success, _, errors) = run(&["check", "--content", "absent.toml"]);
    assert!(
        !success && errors.starts_with("absent.toml : lecture impossible ("),
        "{errors}"
    );

    let broken = folder.write("broken.toml", "schema_version = 1\n");
    let (success, _, errors) = run(&["show", &broken, "--content", CONTENT]);
    assert!(
        !success && errors.contains("cette sauvegarde est abîmée ou incomplète"),
        "{errors}"
    );

    let saved = folder.file("s.toml");
    run(&[
        "run",
        SCENARIO,
        "--content",
        CONTENT,
        "--until",
        "5",
        "--save",
        &saved,
    ]);
    let text = std::fs::read_to_string(&saved).unwrap();
    let foreign = folder.write("foreign.toml", &text.replace("simwright_cli", "other_program"));
    let (success, _, errors) = run(&["show", &foreign, "--content", CONTENT]);
    assert!(
        !success && errors.contains("vient d'une autre application"),
        "{errors}"
    );

    let target = folder.file("no/such/folder.toml");
    let (success, output, errors) = run(&[
        "run",
        SCENARIO,
        "--content",
        CONTENT,
        "--until",
        "5",
        "--save",
        &target,
    ]);
    assert!(
        !success && output.is_empty() && errors.contains("écriture impossible"),
        "{errors}"
    );
}

#[test]
fn help_is_translated_everywhere() {
    for arguments in [
        &["--help"][..],
        &["check", "--help"],
        &["run", "--help"],
        &["resume", "--help"],
        &["show", "--help"],
    ] {
        let (success, output, _) = run(arguments);
        assert!(success);
        assert!(output.contains("Utilisation : simwright"), "{output}");
        // Une clé sans traduction serait affichée telle quelle.
        assert!(!output.contains("help."), "{output}");
        assert!(output.contains("Affiche cette aide"), "{output}");
    }
    assert!(run(&["--version"]).1.starts_with("simwright "));
    assert!(!run(&["run", SCENARIO, "--content", CONTENT, "--until", "99999999999999"]).0);
}

#[test]
fn both_languages_are_complete() {
    let files = ["en", "fr"].map(|name| read(&format!("crates/sim_cli/locales/{name}.toml")));
    let texts = Translations::new("en", files.iter().map(String::as_str)).unwrap();
    assert_eq!(texts.problems(), []);
}

#[test]
fn a_heat_circuit_is_shown() {
    let folder = Folder::new("heat");
    let text = read(SCENARIO)
        + r#"circuit = "workshop:loop"
heat_limit_j = 4_000
[[circuits]]
id = "workshop:loop"
alert_j = 4_500
cooling = [{ power_w = 500 }]
[[commands]]
at_seconds = 11
heat_load = { circuit = "workshop:loop", power_w = 100 }
[[commands]]
at_seconds = 11
cooling = { circuit = "workshop:loop", steps = [{ power_w = 300 }] }
"#;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) = run(&[
        "run",
        &scenario,
        "--content",
        CONTENT,
        "--until",
        "12",
        "--events",
    ]);
    assert!(success, "{errors}");
    for line in [
        "9.000000001 s, workshop:loop : seuil d'alerte dépassé",
        "10 s, workshop:saw : bloquée, circuit thermique trop chaud",
        "11 s, workshop:loop : revenu sous le seuil d'alerte",
        "11 s, workshop:loop : chaleur extérieure 100 W",
        "11 s, workshop:loop : refroidissement changé",
        "  workshop:loop : 4300 J, 100 W reçus, 300 W évacués",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

#[test]
fn a_shared_recharge_is_shown() {
    let folder = Folder::new("shared");
    let text = read(SCENARIO)
        + r#"
[[batteries]]
id = "workshop:pack"
capacity_j = 20_000
charge_j = 0
recharge_w = 700
recharge_priority = 3
[[commands]]
at_seconds = 2
power_limit = { power_w = 1_300 }
[[commands]]
at_seconds = 3
recharge_priority = { battery = "workshop:pack" }
[[commands]]
at_seconds = 4
recharge_priority = { battery = "workshop:pack", value = 1 }
[[commands]]
at_seconds = 5
power_limit = {}
[[commands]]
at_seconds = 6
power_limit = { power_w = 1_100 }
"#;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) =
        run(&["run", &scenario, "--content", CONTENT, "--until", "7", "--events"]);
    assert!(success, "{errors}");
    for line in [
        "2 s, puissance commune : 1300 W",
        "3 s, workshop:pack : recharge par sa propre source",
        "4 s, workshop:pack : recharge commune, priorité 1",
        "5 s, puissance commune sans limite",
        "  workshop:pack : 2100 sur 20000 J, reçoit 100 W sur 700 W demandés",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

#[test]
fn a_market_is_shown() {
    let folder = Folder::new("market");
    let text = read(SCENARIO)
        + r#"
[[inventories]]
id = "workshop:dock"
stocks = [
    { resource = "workshop:wood", capacity = 20, quantity = 8 },
    { resource = "workshop:product", capacity = 5000, quantity = 1000 },
]
[[inventories]]
id = "workshop:ship"
stocks = [
    { resource = "workshop:wood", capacity = 50, quantity = 30 },
    { resource = "workshop:product", capacity = 5000 },
]
[[markets]]
id = "workshop:exchange"
resource = "workshop:wood"
inventory = "workshop:dock"
money = "workshop:product"
till = "workshop:dock"
buys = [{ price = 20 }]
[[commands]]
at_seconds = 1
sell = { market = "workshop:exchange", quantity = 2, from = "workshop:ship", purse = "workshop:ship" }
[[commands]]
at_seconds = 2
sell = { market = "workshop:exchange", quantity = 20, from = "workshop:ship", purse = "workshop:ship" }
[[observers]]
id = "workshop:captain"
[[commands]]
at_seconds = 1
observe = { observer = "workshop:captain", market = "workshop:exchange", delay_seconds = 2 }
[[commands]]
at_seconds = 2
observe = { observer = "workshop:captain", inventory = "workshop:dock", resource = "workshop:wood" }
[[commands]]
at_seconds = 4
observe = { observer = "workshop:captain", machine = "workshop:saw" }
[[commands]]
at_seconds = 3
prices = { market = "workshop:exchange", buys = [{ price = 4 }] }
"#;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) =
        run(&["run", &scenario, "--content", CONTENT, "--until", "4", "--events"]);
    assert!(success, "{errors}");
    for line in [
        "1 s, échange : 2 pour 40",
        "2 s, échange : 10 pour 200, plus de place",
        "3 s, workshop:exchange : nouveaux prix",
        "3 s, workshop:captain reçoit l’état de 1 s : workshop:exchange, stock 10, achète à 20, vend à aucun prix",
        "  workshop:captain, vu à 1 s : workshop:exchange, stock 10, achète à 20, vend à aucun prix",
        "  workshop:captain, vu à 2 s : workshop:dock, workshop:wood : 20",
        "  workshop:captain, vu à 4 s : workshop:saw : cycle en cours, fin à 10 s",
        "  workshop:exchange : achète à 4, vend à aucun prix, par lot de 1",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

#[test]
fn watched_levels_are_shown() {
    let folder = Folder::new("levels");
    let text = read(SCENARIO)
        + r#"
[[batteries]]
id = "workshop:cell"
capacity_j = 50000
[[alarms]]
id = "workshop:wood_low"
inventory = "workshop:yard"
resource = "workshop:wood"
below = 95
[[alarms]]
id = "workshop:cell_low"
battery = "workshop:cell"
below_j = 45000
[[commands]]
at_seconds = 1
battery = { machine = "workshop:saw", battery = "workshop:cell" }
[[commands]]
at_seconds = 21
battery = { machine = "workshop:saw" }
[[commands]]
at_seconds = 40
battery_capacity = { battery = "workshop:cell", capacity_j = 90000 }
[[commands]]
at_seconds = 41
capacity = { inventory = "workshop:shelf", resource = "workshop:product", value = 70 }
[[commands]]
at_seconds = 42
capacity = { inventory = "workshop:shelf", value = 60 }
[[commands]]
at_seconds = 43
alarm = { alarm = "workshop:wood_low", inventory = "workshop:yard", resource = "workshop:wood", below = 50 }
"#;
    let scenario = folder.write("s.toml", &text);
    let (success, output, errors) = run(&[
        "run",
        &scenario,
        "--content",
        CONTENT,
        "--until",
        "44",
        "--events",
    ]);
    assert!(success, "{errors}");
    for line in [
        "1 s, workshop:saw : branchée sur workshop:cell",
        "21 s, workshop:saw : branchée sur l’alimentation commune",
        "30 s, workshop:wood_low : niveau bas",
        "40 s, workshop:cell : capacité de 90000 J",
        "41 s, workshop:shelf, workshop:product : capacité de 70",
        "42 s, workshop:shelf : place commune de 60",
        "43 s, workshop:wood_low : nouveau seuil",
        "43 s, workshop:wood_low : niveau rétabli",
        "  workshop:wood_low : niveau suffisant",
        "  workshop:cell_low : niveau bas",
    ] {
        assert!(output.lines().any(|found| found == line), "{line}\n{output}");
    }
}

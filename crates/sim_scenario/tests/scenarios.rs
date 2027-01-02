//! Un scénario écrit dans un fichier donne le même monde qu'un scénario écrit en Rust.
#![allow(clippy::unwrap_used)]

use std::fmt::Display;

use sim_content::{Catalog, Diagnostic, Problem};
use sim_engine::{Engine, Event, Shortfall, Side, SimDuration, SimTime, Subject};
use sim_industry::{Blocked, Status};
use sim_localization::Translations;
use sim_resources::Refusal;
use sim_scenario::{LOCALES, Scenario};
use sim_units::{Energy, Power};

const SECOND: u64 = 1_000_000_000;
const CONTENT: &str = include_str!("../../../examples/workshop/content.toml");
const REFERENCE: &str = include_str!("../../../examples/workshop/scenario.toml");

fn catalog(content: &str) -> Catalog {
    Catalog::load([("content.toml", content)]).unwrap()
}

fn load(text: &str) -> Scenario {
    Scenario::load("s.toml", text, &catalog(CONTENT)).unwrap()
}

/// Le texte anglais est celui de `Display`, et chaque phrase attendue est traduite.
fn check_translations(found: &[Diagnostic]) {
    let texts = Translations::new("en", sim_content::LOCALES.iter().chain(LOCALES).copied()).unwrap();
    assert_eq!(texts.problems(), []);
    for diagnostic in found {
        let say = |language: &'static str| {
            let texts = &texts;
            move |key: &str, arguments: &[(&str, &dyn Display)]| texts.text(language, key, arguments)
        };
        assert_eq!(diagnostic.translate(say("en")), diagnostic.to_string());
        assert_ne!(diagnostic.translate(say("fr")), diagnostic.to_string());
        if let Problem::Expected(what) = diagnostic.problem {
            assert_ne!(texts.text("fr", what, &[]), what);
        }
    }
}

fn errors(text: &str) -> Vec<String> {
    let found = Scenario::load("s.toml", text, &catalog(CONTENT)).unwrap_err();
    check_translations(&found);
    found.iter().map(ToString::to_string).collect()
}

fn run(engine: &mut Engine, seconds: u64) -> Vec<(u64, Event)> {
    let mut log = Vec::new();
    engine
        .run_until(SimTime(seconds * SECOND), |at, event| {
            log.push((at.0 / SECOND, event));
        })
        .unwrap();
    log
}

#[test]
fn the_reference_file_equals_the_world_built_by_hand() {
    let catalog = catalog(CONTENT);
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let stores = engine.stores_mut();
    let (yard, shelf) = (stores.add_inventory().unwrap(), stores.add_inventory().unwrap());
    let wood = catalog.resource_id("workshop:wood").unwrap();
    let product = catalog.resource_id("workshop:product").unwrap();
    stores.open(yard, wood, 1_000, 100).unwrap();
    stores.open(shelf, product, 50, 0).unwrap();
    engine.set_power_limit(Power::from_watts(1_000));
    let recipe = catalog.recipe("workshop:make_product").unwrap().clone();
    let saw = engine.add_machine(recipe, yard, shelf);

    let mut scenario = load(REFERENCE);
    assert_eq!(scenario.key, "workshop:reference");
    assert_eq!(scenario.engine, engine);
    assert_eq!(scenario.names.inventories["workshop:yard"], yard);
    assert_eq!(scenario.names.inventories["workshop:shelf"], shelf);
    assert_eq!(scenario.names.machines["workshop:saw"], saw);

    for (seconds, wood_left, products) in [(155, 70, 15), (300, 40, 30), (500, 0, 50)] {
        run(&mut scenario.engine, seconds);
        let total = |place, resource| scenario.engine.stores().balance(place, resource).unwrap().total;
        assert_eq!((total(yard, wood), total(shelf, product)), (wood_left, products));
        assert_eq!(
            scenario.engine.energy_used(),
            Energy::from_joules(seconds * 1_000)
        );
    }
    assert!(matches!(
        scenario.engine.machine(saw),
        Some(Status::Blocked(Blocked::Stores(Refusal::NotEnoughStock { .. })))
    ));
}

#[test]
fn a_recipe_changes_without_compiling() {
    let faster = CONTENT.replace("duration_seconds = 10", "duration_seconds = 5");
    let mut scenario = Scenario::load("s.toml", REFERENCE, &catalog(&faster)).unwrap();
    let ends = run(&mut scenario.engine, 20)
        .iter()
        .filter(|(_, event)| matches!(event, Event::Finished(_)))
        .count();
    assert_eq!(ends, 4);
}

const COMMANDS: &str = r#"
[[commands]]
at_seconds = 15
stop = "workshop:saw"

[[commands]]
at_seconds = 20
transfer = { resource = "workshop:product", quantity = 2, from = "workshop:shelf", to = "workshop:truck" }

[[commands]]
at_seconds = 40
start = "workshop:saw"

[[inventories]]
id = "workshop:truck"
stocks = [{ resource = "workshop:product", capacity = 5 }]
"#;

#[test]
fn commands_run_at_their_date() {
    let mut scenario = load(&(REFERENCE.to_owned() + COMMANDS));
    let saw = scenario.names.machines["workshop:saw"];
    let log = run(&mut scenario.engine, 50);
    let has = |at, wanted| log.contains(&(at, wanted));
    assert!(has(15, Event::MachineChanged(saw, false)));
    assert!(has(20, Event::Finished(saw)));
    assert!(
        log.iter()
            .any(|(at, event)| *at == 20 && matches!(event, Event::Transferred(_)))
    );
    assert!(has(40, Event::Started(saw)));
    assert!(!has(20, Event::Started(saw)));
}

#[test]
fn orders_change_at_their_date() {
    let second = r#"cycles = 3
[[machines]]
id = "workshop:lathe"
recipe = "workshop:make_product"
from = "workshop:yard"
to = "workshop:shelf"
cycles = 1
priority = 1
[[commands]]
at_seconds = 5
priority = { machine = "workshop:saw", value = 2 }
[[commands]]
at_seconds = 15
cycles = { machine = "workshop:lathe", value = 2 }
[[commands]]
at_seconds = 45
cycles = { machine = "workshop:lathe" }
"#;
    let mut scenario = load(&(REFERENCE.to_owned() + second));
    let (saw, lathe) = (
        scenario.names.machines["workshop:saw"],
        scenario.names.machines["workshop:lathe"],
    );
    let starts: Vec<_> = run(&mut scenario.engine, 60)
        .into_iter()
        .filter_map(|(at, event)| match event {
            Event::Started(id) => Some((at, id)),
            _ => None,
        })
        .collect();
    // La puissance ne suffit que pour une machine à la fois.
    assert_eq!(
        starts,
        [
            (0, saw),
            (10, lathe),
            (20, lathe),
            (30, lathe),
            (40, saw),
            (50, lathe),
            (60, lathe)
        ]
    );
    let wrong = second
        .replace(
            "value = 2 }\n[[commands]]\nat_seconds = 15",
            "value = -1 }\n[[commands]]\nat_seconds = 15",
        )
        .replace("cycles = { machine = \"workshop:lathe\" }", "cycles = 3");
    let found = errors(&(REFERENCE.to_owned() + &wrong));
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].contains("commands[0].priority.value: expected a whole number within limits"));
    assert!(found[1].contains("commands[2].cycles: expected a table"));
}

#[test]
fn several_transfers_can_be_done_together() {
    let extra = r#"
[[commands]]
at_seconds = 15
transfer = [
    { resource = "workshop:wood", quantity = 3, from = "workshop:yard", to = "workshop:depot" },
    { resource = "workshop:wood", quantity = 1, from = "workshop:depot", to = "workshop:yard" },
]
[[inventories]]
id = "workshop:depot"
stocks = [{ resource = "workshop:wood", capacity = 3 }]
"#;
    let text = REFERENCE.to_owned() + extra;
    let mut scenario = load(&text);
    let (depot, wood) = (
        scenario.names.inventories["workshop:depot"],
        catalog(CONTENT).resource_id("workshop:wood").unwrap(),
    );
    let log = run(&mut scenario.engine, 15);
    assert!(
        log.iter()
            .any(|(at, event)| *at == 15 && matches!(event, Event::Transferred(_)))
    );
    assert_eq!(scenario.engine.stores().balance(depot, wood).unwrap().total, 2);

    let found = errors(&text.replace("quantity = 1, from", "quantity = 0, from"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("commands[0].transfer[1].quantity: expected"),
        "{found:?}"
    );
    let empty = REFERENCE.to_owned() + "[[commands]]\nat_seconds = 1\ntransfer = []\n";
    let found = errors(&empty);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].ends_with("commands[0].transfer: expected at least one transfer"),
        "{found:?}"
    );
}

#[test]
fn a_machine_can_keep_its_inputs() {
    let extra = r#"keep_inputs = true
[[commands]]
at_seconds = 5
keep_inputs = { machine = "workshop:saw", value = false }
"#;
    let mut scenario = load(&(REFERENCE.to_owned() + extra));
    let saw = scenario.names.machines["workshop:saw"];
    let log = run(&mut scenario.engine, 6);
    // L'événement n'existe que si le réglage était actif au départ.
    assert!(log.contains(&(5, Event::KeepInputsChanged(saw, false))));
    let wrong = extra
        .replace("keep_inputs = true", "keep_inputs = 1")
        .replace(", value = false", "");
    let found = errors(&(REFERENCE.to_owned() + &wrong));
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].ends_with("machines[0].keep_inputs: expected true or false"),
        "{found:?}"
    );
    assert!(
        found[1].ends_with("commands[0].keep_inputs.value: expected true or false"),
        "{found:?}"
    );
}

#[test]
fn a_place_can_share_its_capacity() {
    let hold = r#"
[[inventories]]
id = "workshop:hold"
capacity = 20
stocks = [
    { resource = "workshop:wood", quantity = 5 },
    { resource = "workshop:product", quantity = 2, unit_space = 3 },
]
[[commands]]
at_seconds = 1
transfer = { resource = "workshop:wood", quantity = 9, from = "workshop:yard", to = "workshop:hold" }
[[commands]]
at_seconds = 2
transfer = { resource = "workshop:wood", quantity = 1, from = "workshop:yard", to = "workshop:hold" }
"#;
    let mut scenario = load(&(REFERENCE.to_owned() + hold));
    let place = scenario.names.inventories["workshop:hold"];
    assert_eq!(scenario.engine.stores().space(place).unwrap().free(), 9);
    let log = run(&mut scenario.engine, 5);
    assert!(
        log.iter()
            .any(|(at, event)| *at == 1 && matches!(event, Event::Transferred(_)))
    );
    assert!(log.iter().any(|(at, event)| *at == 2
        && matches!(
            event,
            Event::Refused(
                _,
                Refusal::NotEnoughSpace {
                    needed: 1,
                    free: 0,
                    ..
                }
            )
        )));
    for (capacity, expected) in [
        (
            "capacity = 10",
            "inventories[2].capacity: expected a capacity that holds all the stocks",
        ),
        (
            "capacity = -1",
            "inventories[2].capacity: expected a whole number within limits",
        ),
    ] {
        let found = errors(&(REFERENCE.to_owned() + &hold.replace("capacity = 20", capacity)));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(expected), "{found:?}");
    }
}

#[test]
fn limits_and_cycles_are_optional() {
    let text = REFERENCE.replace(
        "power_limit_w = 1000",
        "step_seconds = 5\nenergy_budget_j = 25_000",
    ) + "cycles = 3\n";
    let mut scenario = load(&text);
    let saw = scenario.names.machines["workshop:saw"];
    run(&mut scenario.engine, 100);
    assert!(matches!(
        scenario.engine.machine(saw),
        Some(Status::Blocked(Blocked::Energy { .. }))
    ));
    scenario.engine.pause();
    scenario.engine.step(|_, _| {}).unwrap();
    assert_eq!(scenario.engine.now(), SimTime(105 * SECOND));

    let mut ordered = load(&(REFERENCE.to_owned() + "cycles = 3\n"));
    run(&mut ordered.engine, 100);
    assert_eq!(ordered.engine.machine(saw), Some(Status::Done));
}

#[test]
fn every_error_is_reported_with_its_line() {
    let text = r#"schema_version = 1
id = "Reference"
power_limit_w = -1
colour = 1
[[inventories]]
id = "a:yard"
stocks = [
    { resource = "workshop:wood", capacity = 1, quantity = 2 },
    { resource = "workshop:product", capacity = 1 },
    { resource = "workshop:product", capacity = 1 },
    { resource = "workshop:iron", capacity = 1 },
    { resource = "workshop:wood" },
]
[[inventories]]
id = "a:yard"
[[inventories]]
id = "a:empty"
[[machines]]
id = "a:saw"
recipe = "workshop:dance"
from = "a:yard"
to = "a:moon"
[[machines]]
id = "a:press"
recipe = "workshop:make_product"
from = "a:empty"
to = "a:yard"
[[commands]]
at_seconds = 0
stop = "a:saw"
[[commands]]
at_seconds = 1
stop = "a:robot"
[[commands]]
at_seconds = 1
start = "a:press"
stop = "a:press"
[[commands]]
at_seconds = 1
transfer = 3
[[commands]]
at_seconds = 1
transfer = { resource = "workshop:wood", quantity = 0, from = "a:yard", to = "a:yard" }
"#;
    assert_eq!(
        errors(text),
        [
            "s.toml:2: id: expected a key such as \"workshop:plank\"",
            "s.toml:3: power_limit_w: expected a whole number within limits",
            "s.toml:4: colour: unknown field",
            "s.toml:8: inventories[0].stocks[0].quantity: expected a quantity within the capacity",
            "s.toml:10: inventories[0].stocks[2].resource: expected a resource not yet listed in this inventory",
            "s.toml:11: inventories[0].stocks[3].resource: no resource is called \"workshop:iron\"",
            "s.toml:12: inventories[0].stocks[4].capacity: missing field",
            "s.toml:15: inventories[1].id: already defined in s.toml:5",
            "s.toml:20: machines[0].recipe: nothing of this kind is called \"workshop:dance\"",
            "s.toml:22: machines[0].to: nothing of this kind is called \"a:moon\"",
            "s.toml:26: machines[1].from: expected an inventory that lists every resource of the recipe",
            "s.toml:29: commands[0].at_seconds: expected a whole number within limits",
            "s.toml:33: commands[1].stop: nothing of this kind is called \"a:robot\"",
            "s.toml:34: commands[2]: expected exactly one of start, stop, maintain, recipe, priority, cycles, keep_inputs, recharge, recharge_priority, power_limit, heat_load, cooling, source, sell, buy, prices, observe, battery, battery_capacity, capacity, alarm and transfer",
            "s.toml:40: commands[3].transfer: expected a table",
            "s.toml:43: commands[4].transfer.quantity: expected a whole number within limits",
            "s.toml:43: commands[4].transfer.to: expected another inventory than the source",
        ]
    );
}

#[test]
fn another_version_or_a_broken_file_is_refused() {
    assert_eq!(
        errors("schema_version = 2\nfuture = 1"),
        ["s.toml:1: schema_version: expected the supported version, 1"]
    );
    assert!(errors("id = ")[0].starts_with("s.toml:1: invalid TOML"));
    // Un contenu n'est pas un scénario.
    assert!(
        errors(CONTENT)
            .iter()
            .any(|error| error.ends_with("id: missing field"))
    );
}

const ROBOT: &str = r#"battery = "workshop:pack"

[[batteries]]
id = "workshop:pack"
capacity_j = 20_000
charge_j = 10_000

[[commands]]
at_seconds = 15
recharge = { battery = "workshop:pack", power_w = 500 }
"#;

#[test]
fn a_machine_runs_on_a_battery() {
    let text = REFERENCE.to_owned() + ROBOT;
    let mut scenario = load(&text);
    let saw = scenario.names.machines["workshop:saw"];
    let pack = scenario.names.batteries["workshop:pack"];
    let log = run(&mut scenario.engine, 35);
    let has = |at, wanted| log.contains(&(at, wanted));
    assert!(
        has(0, Event::Started(saw)) && has(35, Event::Started(saw)),
        "{log:?}"
    );
    assert!(has(
        15,
        Event::RechargeChanged(pack, Power::from_watts(500).unwrap())
    ));
    assert!(!log.contains(&(10, Event::Started(saw))));

    // Par défaut, une batterie est pleine et débranchée.
    let full = load(&text.replace("charge_j = 10_000\n", ""));
    let state = full.engine.battery(pack).unwrap();
    assert_eq!((state.charge, state.recharge), (state.capacity, Power::default()));

    for (old, new, expected) in [
        (
            "charge_j = 10_000",
            "charge_j = 20_001",
            "batteries[0].charge_j: expected a charge within the capacity",
        ),
        (
            "capacity_j = 20_000\ncharge_j = 10_000",
            "capacity_j = 9_999",
            "machines[0].battery: expected a battery that holds the energy of a full cycle",
        ),
        (
            "capacity_j = 20_000",
            "",
            "batteries[0].capacity_j: missing field",
        ),
        (
            "power_w = 500",
            "power_w = -1",
            "commands[0].recharge.power_w: expected a whole number within limits",
        ),
        (
            "{ battery = \"workshop:pack\"",
            "{ battery = \"workshop:saw\"",
            "commands[0].recharge.battery: nothing of this kind is called \"workshop:saw\"",
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let found = errors(&text.replace(old, new));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(expected), "{found:?}");
    }
}

/// La scie s'use en trois cycles. Un entretien prend deux bois et rend un produit, en 10 s.
const WORN: &str = r#"maintenance = { limit = 3, wear = 1, repair = "workshop:make_product", recipe = "workshop:make_product", from = "workshop:yard", to = "workshop:shelf" }

[[commands]]
at_seconds = 25
maintain = "workshop:saw"
"#;

#[test]
fn a_machine_wears_out_and_is_maintained() {
    let text = REFERENCE.to_owned() + WORN;
    let mut scenario = load(&text);
    let saw = scenario.names.machines["workshop:saw"];
    assert_eq!(scenario.engine.wear(saw).unwrap().cycles, 1);
    let log = run(&mut scenario.engine, 35);
    for wanted in [
        (20, Event::Blocked(saw, Blocked::Worn)),
        (25, Event::MaintenanceStarted(saw)),
        (35, Event::MaintenanceFinished(saw)),
        (35, Event::Started(saw)),
    ] {
        assert!(log.contains(&wanted), "{wanted:?} {log:?}");
    }
    for (old, new, expected) in [
        (
            "limit = 3",
            "limit = 0",
            "machines[0].maintenance.limit: expected a whole number within limits",
        ),
        (
            "repair = \"workshop:make_product\"",
            "repair = \"workshop:dance\"",
            "machines[0].maintenance.repair: nothing of this kind is called \"workshop:dance\"",
        ),
        (
            "maintenance = {",
            "maintenance = 3 # {",
            "machines[0].maintenance: expected a table",
        ),
        (
            "from = \"workshop:yard\", to = \"workshop:shelf\" }",
            "from = \"workshop:yard\" }",
            "machines[0].maintenance.to: expected an inventory that lists every resource of the recipe",
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let found = errors(&text.replace(old, new));
        assert!(found[0].ends_with(expected), "{found:?}");
    }
    let found = errors(&(REFERENCE.to_owned() + WORN.split_once("}\n").unwrap().1));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("commands[0].maintain: expected a machine with a maintenance"));
}

const CHANGE: &str = r#"
[[inventories]]
id = "workshop:store"
stocks = [
    { resource = "workshop:wood", capacity = 50, quantity = 10 },
    { resource = "workshop:product", capacity = 50 },
]

[[commands]]
at_seconds = 15
recipe = { machine = "workshop:saw", recipe = "workshop:make_product", from = "workshop:store", to = "workshop:store" }
"#;

#[test]
fn a_machine_changes_its_recipe_and_its_places() {
    let text = REFERENCE.to_owned() + CHANGE;
    let mut scenario = load(&text);
    let saw = scenario.names.machines["workshop:saw"];
    let store = scenario.names.inventories["workshop:store"];
    let log = run(&mut scenario.engine, 40);
    assert!(log.contains(&(15, Event::RecipeChanged(saw))));
    let product = catalog(CONTENT).resource_id("workshop:product").unwrap();
    let made = |place| scenario.engine.stores().balance(place, product).unwrap().total;
    // Le cycle commencé à 10 s va encore au premier lieu.
    assert_eq!(
        (made(scenario.names.inventories["workshop:shelf"]), made(store)),
        (2, 2)
    );
    let found = errors(&text.replace("to = \"workshop:store\" }", "to = \"workshop:yard\" }"));
    assert!(
        found[0].ends_with(
            "commands[0].recipe.to: expected an inventory that lists every resource of the recipe"
        ),
        "{found:?}"
    );
}

const DELIVERIES: &str = r#"
[[sources]]
id = "workshop:supplier"
seed = 7
shortest_seconds = 20
longest_seconds = 60
to = "workshop:yard"
lots = [{ resource = "workshop:wood", least = 5, most = 15, weight = 3 }, { resource = "workshop:wood", least = 1, most = 1 }]

[[commands]]
at_seconds = 500
source = { source = "workshop:supplier", value = false }
"#;

#[test]
fn deliveries_come_from_a_file() {
    let text = REFERENCE.to_owned() + DELIVERIES;
    let mut scenario = load(&text);
    let supplier = scenario.names.sources["workshop:supplier"];
    let log = run(&mut scenario.engine, 1_000);
    let arrivals: Vec<_> = log
        .iter()
        .filter(|(_, event)| matches!(event, Event::Arrived { .. }))
        .collect();
    assert!((8..=25).contains(&arrivals.len()), "{arrivals:?}");
    assert!(arrivals.iter().all(|(at, _)| *at <= 500));
    assert!(log.contains(&(500, Event::SourceChanged(supplier, false))));
    assert_eq!(run(&mut load(&text).engine, 1_000), log);
    assert_ne!(
        run(&mut load(&text.replace("seed = 7", "seed = 8")).engine, 1_000),
        log
    );

    for (old, new, expected) in [
        (
            "longest_seconds = 60",
            "longest_seconds = 19",
            "sources[0].longest_seconds: expected a delay not shorter than the shortest",
        ),
        (
            "most = 15",
            "most = 4",
            "sources[0].lots[0].most: expected a quantity not smaller than the least",
        ),
        (
            "weight = 3 }, { resource = \"workshop:wood\", least = 1, most = 1 }",
            "weight = 0 }",
            "sources[0].lots: expected at least one lot with a weight",
        ),
        (
            "to = \"workshop:yard\"\nlots",
            "to = \"workshop:shelf\"\nlots",
            "sources[0].to: expected an inventory that lists every resource of the lots",
        ),
        ("lots = [", "# [", "sources[0].lots: missing field"),
        (
            "value = false",
            "value = 0",
            "commands[0].source.value: expected true or false",
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let found = errors(&text.replace(old, new));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(expected), "{found:?}");
    }
}

/// La scie chauffe de 1 000 W, et 500 W sont évacués.
const HOT: &str = r#"circuit = "workshop:loop"
heat_limit_j = 4_000

[[circuits]]
id = "workshop:loop"
alert_j = 4_500
cooling = [{ power_w = 500 }, { from_j = 9_000, power_w = 800 }]

[[commands]]
at_seconds = 15
heat_load = { circuit = "workshop:loop", power_w = 100 }

[[commands]]
at_seconds = 16
cooling = { circuit = "workshop:loop", steps = [{ from_j = 10, power_w = 0 }] }
"#;

#[test]
fn a_machine_waits_for_its_heat_circuit() {
    let text = REFERENCE.to_owned() + HOT;
    let mut scenario = load(&text);
    let saw = scenario.names.machines["workshop:saw"];
    let circuit = scenario.names.circuits["workshop:loop"];
    let log = run(&mut scenario.engine, 20);
    for wanted in [
        (9, Event::Overheated(circuit)),
        (11, Event::Cooled(circuit)),
        (12, Event::Started(saw)),
        (
            15,
            Event::HeatLoadChanged(circuit, Power::from_watts(100).unwrap()),
        ),
        (16, Event::CoolingChanged(circuit)),
    ] {
        assert!(log.contains(&wanted), "{wanted:?} {log:?}");
    }
    // 4 000 J à 12 s, puis 500 W pendant 3 s, 600 W pendant 1 s et 1 100 W pendant 4 s.
    let state = scenario.engine.circuit(circuit).unwrap();
    assert_eq!(state.heat, Energy::from_joules(10_500));

    for (old, new, expected) in [
        (
            "circuit = \"workshop:loop\"\nheat_limit_j",
            "heat_limit_j",
            "machines[0].heat_limit_j: expected a heat circuit for this limit",
        ),
        (
            "circuit = \"workshop:loop\"\nheat_limit_j",
            "circuit = \"workshop:saw\"\nheat_limit_j",
            "machines[0].circuit: nothing of this kind is called \"workshop:saw\"",
        ),
        (
            "power_w = 800",
            "power_w = 400",
            "circuits[0].cooling: expected steps in order, each one cooling at least as much as the one before",
        ),
        (
            "{ power_w = 500 }",
            "{ }",
            "circuits[0].cooling[0].power_w: missing field",
        ),
        (
            "cooling = [{ power_w = 500 }, { from_j = 9_000, power_w = 800 }]",
            "",
            "circuits[0].cooling: missing field",
        ),
        (
            "from_j = 10,",
            "from_j = -1,",
            "commands[1].cooling.steps[0].from_j: expected a whole number within limits",
        ),
        (
            "power_w = 100 }",
            "power_w = 100, colour = 1 }",
            "commands[0].heat_load.colour: unknown field",
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let found = errors(&text.replace(old, new));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(expected), "{found:?}");
    }
}

/// La scie prend 1 000 W sur 1 200 W ; la batterie se contente du reste.
const SHARED: &str = r#"
[[batteries]]
id = "workshop:pack"
capacity_j = 20_000
charge_j = 0
recharge_w = 700
recharge_priority = 3

[[commands]]
at_seconds = 5
recharge_priority = { battery = "workshop:pack", value = 0 }

[[commands]]
at_seconds = 12
power_limit = { power_w = 400 }

[[commands]]
at_seconds = 14
power_limit = {}

[[commands]]
at_seconds = 15
recharge_priority = { battery = "workshop:pack" }
"#;

#[test]
fn a_battery_shares_the_common_power() {
    let text = REFERENCE.replace("power_limit_w = 1000", "power_limit_w = 1_200") + SHARED;
    assert!(text.contains("1_200"));
    let mut scenario = load(&text);
    let pack = scenario.names.batteries["workshop:pack"];
    let mut charges = Vec::new();
    let mut log = Vec::new();
    for second in [5, 10, 12, 14, 16] {
        log.extend(run(&mut scenario.engine, second));
        let state = scenario.engine.battery(pack).unwrap();
        charges.push((state.charge.joules().0, state.received.milliwatts() / 1_000));
    }
    // À rang égal, la scie repart avant la recharge. Après la panne, son cycle prend tout.
    assert_eq!(
        charges,
        [(1_000, 200), (2_000, 200), (2_400, 0), (2_400, 700), (3_800, 700)]
    );
    for wanted in [
        (5, Event::RechargePriorityChanged(pack, Some(0))),
        (12, Event::PowerLimitChanged(Power::from_watts(400))),
        (14, Event::PowerLimitChanged(None)),
        (15, Event::RechargePriorityChanged(pack, None)),
    ] {
        assert!(log.contains(&wanted), "{wanted:?} {log:?}");
    }
    for (old, new, expected) in [
        (
            "recharge_priority = 3",
            "recharge_priority = -3",
            "batteries[0].recharge_priority: expected a whole number within limits",
        ),
        (
            "power_w = 400",
            "power_w = -4",
            "commands[1].power_limit.power_w: expected a whole number within limits",
        ),
        (
            "value = 0",
            "level = 0",
            "commands[0].recharge_priority.level: unknown field",
        ),
    ] {
        let found = errors(&text.replace(old, new));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(expected), "{found:?}");
    }
}

/// Le quai paie en produits finis : toute ressource peut servir de monnaie.
const MARKET: &str = r#"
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
lot = 2
buys = [{ price = 20 }, { from = 10, price = 10 }]
sells = [{ price = 30 }]

[[commands]]
at_seconds = 1
sell = { market = "workshop:exchange", quantity = 30, from = "workshop:ship", purse = "workshop:ship" }

[[commands]]
at_seconds = 2
buy = { market = "workshop:exchange", quantity = 9, to = "workshop:ship", purse = "workshop:ship", limit = 30, whole = true }

[[commands]]
at_seconds = 3
prices = { market = "workshop:exchange", buys = [{ price = 4 }] }
"#;

#[test]
fn a_market_is_described_in_a_file() {
    let text = format!("{REFERENCE}{MARKET}");
    let mut scenario = load(&text);
    let market = scenario.names.markets["workshop:exchange"];
    let log = run(&mut scenario.engine, 4);
    let trades: Vec<_> = log
        .iter()
        .filter_map(|(at, event)| match event {
            Event::Traded(_, quote) => Some((*at, quote.amount, quote.total, quote.shortfall)),
            _ => None,
        })
        .collect();
    // 2 unités à 10, puis 10 à 5. Le rachat de 9 unités coûterait 135.
    assert_eq!(
        trades,
        [
            (1, 12, 70, Some(Shortfall::Room)),
            (2, 0, 0, Some(Shortfall::Money)),
        ]
    );
    assert!(log.contains(&(3, Event::PricesChanged(market))));
    let market = scenario.engine.market(market).unwrap();
    assert_eq!(market.price(Side::Sell, 20), Some(4));
    assert_eq!(market.price(Side::Buy, 20), None);

    // Sans taille de lot, les prix sont ceux d'une unité.
    let single = load(&text.replace("lot = 2\n", ""));
    let market = single.names.markets["workshop:exchange"];
    assert_eq!(single.engine.market(market).unwrap().lot.get(), 1);
}

#[test]
fn mistakes_in_a_market_are_located() {
    let text = format!("{REFERENCE}{MARKET}");
    let falling = "expected prices that never rise with the stock, and never pay more than the market asks";
    for (old, new, expected) in [
        (
            "lot = 2",
            "lot = 0",
            "markets[0].lot: expected a whole number within limits".to_owned(),
        ),
        (
            "sells = [{ price = 30 }]",
            "sells = [{ price = 3 }]",
            format!("markets[0].buys: {falling}"),
        ),
        (
            "buys = [{ price = 4 }]",
            "sells = [{ price = 4 }, { price = 3 }]",
            format!("commands[2].prices.sells: {falling}"),
        ),
        (
            "{ from = 10, price = 10 }",
            "{ from = 10 }",
            "markets[0].buys[1].price: missing field".to_owned(),
        ),
        (
            "from = 10",
            "above = 10",
            "markets[0].buys[1].above: unknown field".to_owned(),
        ),
        (
            "inventory = \"workshop:dock\"",
            "inventory = \"workshop:shelf\"",
            "markets[0].inventory: expected an inventory that lists the resource of the market".to_owned(),
        ),
        (
            "till = \"workshop:dock\"",
            "till = \"workshop:yard\"",
            "markets[0].till: expected an inventory that lists the money of the market".to_owned(),
        ),
        (
            "money = \"workshop:product\"",
            "money = \"workshop:wood\"",
            "markets[0].money: expected another resource than the one on sale".to_owned(),
        ),
        (
            "quantity = 9",
            "quantity = 0",
            "commands[1].buy.quantity: expected a whole number within limits".to_owned(),
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let found = errors(&text.replace(old, new));
        assert!(
            found.iter().any(|line| line.ends_with(&expected)),
            "{expected}\n{found:?}"
        );
    }
    // Un client ne commerce pas avec son propre lieu.
    let own = text.replace("from = \"workshop:ship\"", "from = \"workshop:dock\"");
    assert_eq!(errors(&own).len(), 1);
}

#[test]
fn an_observer_is_described_in_a_file() {
    let text = format!("{REFERENCE}{MARKET}")
        + r#"
[[observers]]
id = "workshop:captain"

[[commands]]
at_seconds = 1
observe = { observer = "workshop:captain", market = "workshop:exchange", delay_seconds = 5 }

[[commands]]
at_seconds = 4
observe = { observer = "workshop:captain", machine = "workshop:saw", delay_seconds = 0 }

[[commands]]
at_seconds = 4
observe = { observer = "workshop:captain", inventory = "workshop:dock", resource = "workshop:wood" }
"#;
    let mut scenario = load(&text);
    let captain = scenario.names.observers["workshop:captain"];
    run(&mut scenario.engine, 5);
    assert_eq!(scenario.engine.observations(captain).count(), 2);
    run(&mut scenario.engine, 6);
    let market = Subject::Market(scenario.names.markets["workshop:exchange"]);
    let known = scenario.engine.known(captain, market).unwrap();
    assert_eq!(
        (known.sent, known.received),
        (SimTime(SECOND), SimTime(6 * SECOND))
    );
    let one = "commands[3].observe: expected one market, one machine, or one resource in one inventory";
    for (old, new, expected) in [
        ("market = \"workshop:exchange\", delay", "delay", one),
        (
            "market = \"workshop:exchange\", delay",
            "market = \"workshop:exchange\", machine = \"workshop:saw\", delay",
            one,
        ),
        (
            "delay_seconds = 5",
            "delay_seconds = -5",
            "commands[3].observe.delay_seconds: expected a whole number within limits",
        ),
        (
            "inventory = \"workshop:dock\", resource = \"workshop:wood\" }",
            "inventory = \"workshop:dock\" }",
            "commands[5].observe.resource: missing field",
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let found = errors(&text.replace(old, new));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(expected), "{found:?}");
    }
    // Un stock que ce lieu n'accepte pas est refusé par le moteur.
    let absent = text.replace(
        "inventory = \"workshop:dock\", resource = \"workshop:wood\" }",
        "inventory = \"workshop:shelf\", resource = \"workshop:wood\" }",
    );
    assert_eq!(errors(&absent).len(), 1);
}

const GAUGES: &str = r#"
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

#[test]
fn watched_levels_and_capacities_are_described_in_a_file() {
    let text = format!("{REFERENCE}{GAUGES}");
    let mut scenario = load(&text);
    let (wood, cell) = (
        scenario.names.alarms["workshop:wood_low"],
        scenario.names.alarms["workshop:cell_low"],
    );
    let log = run(&mut scenario.engine, 50);
    let signals: Vec<_> = log
        .iter()
        .filter_map(|(at, event)| match event {
            Event::LevelLow(id, low) => Some((*at, *id, *low)),
            _ => None,
        })
        .collect();
    // Cycles sur batterie de 10 à 30 s, à 1 000 W ; 94 de bois à 30 s.
    assert_eq!(signals, [(15, cell, true), (30, wood, true), (43, wood, false)]);
    let shelf = scenario.names.inventories["workshop:shelf"];
    let product = catalog(CONTENT).resource_id("workshop:product").unwrap();
    let stores = scenario.engine.stores();
    assert_eq!(stores.balance(shelf, product).unwrap().capacity, 70);
    assert_eq!(stores.space(shelf).unwrap().capacity, 60);
    let battery = scenario
        .engine
        .battery(scenario.names.batteries["workshop:cell"])
        .unwrap();
    assert_eq!(battery.capacity, Energy::from_joules(90_000));

    let one = "alarms[0]: expected one battery, or one resource in one inventory";
    for (old, new, expected) in [
        (
            "inventory = \"workshop:yard\"\nresource = \"workshop:wood\"\nbelow",
            "below",
            one,
        ),
        ("below = 95", "below = 95\nbattery = \"workshop:cell\"", one),
        (
            "inventory = \"workshop:yard\"\nresource",
            "inventory = \"workshop:shelf\"\nresource",
            "alarms[0].resource: expected an inventory that accepts this resource",
        ),
        (
            "below_j = 45000",
            "below = 45000",
            "alarms[1].below: unknown field",
        ),
        (
            "machine = \"workshop:saw\", battery = \"workshop:cell\"",
            "machine = \"workshop:saw\", battery = \"workshop:none\"",
            "battery.battery: nothing of this kind is called \"workshop:none\"",
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let found = errors(&text.replacen(old, new, 1));
        assert!(
            found.iter().any(|error| error.ends_with(expected)),
            "{expected}\n{found:?}"
        );
    }
}

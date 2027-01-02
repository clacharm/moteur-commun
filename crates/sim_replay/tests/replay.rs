//! Une partie rejouée donne le même monde et les mêmes événements que l'originale.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroU32;
use std::time::Duration;

use sim_content::Catalog;
use sim_engine::{
    Alarm, AppointmentId, Command, Engine, Error, Event, Lot, Market, PriceStep, Prices, Random, Side,
    SimDuration, SimTime, Source, SourceId, Subject, SystemId, Trade,
};
use sim_industry::{Battery, BatteryId, Circuit, CoolingStep, HeatLink, MachineId, Maintenance, Recipe};
use sim_localization::Translations;
use sim_persistence::Error as FileError;
use sim_replay::{Answer, Divergence, Journal, LOCALES, Recorder, Request};
use sim_resources::{InventoryId, Line, Refusal, ResourceId};
use sim_units::{Energy, Power};

const SECOND: u64 = 1_000_000_000;
const CONTENT: &str = r#"
schema_version = 1
[[resources]]
id = "space:ore"
unit = "piece"
[[resources]]
id = "space:plate"
unit = "piece"
[[recipes]]
id = "space:roll"
duration_seconds = 7
power_w = 1000
inputs = [{ resource = "space:ore", quantity = 2 }]
outputs = [{ resource = "space:plate", quantity = 1 }]
"#;

type Log = Vec<(SimTime, Event)>;

fn catalog(extra: &str) -> Catalog {
    Catalog::load([("a.toml", CONTENT), ("b.toml", extra)]).unwrap()
}

fn base() -> Catalog {
    catalog("schema_version = 1")
}

struct World {
    recorder: Recorder,
    dock: InventoryId,
    hold: InventoryId,
    machines: [MachineId; 2],
    battery: BatteryId,
    source: SourceId,
    recipes: [Recipe; 2],
    ore: ResourceId,
    plate: ResourceId,
}

fn world() -> World {
    let catalog = base();
    let (ore, plate) = (
        catalog.resource_id("space:ore").unwrap(),
        catalog.resource_id("space:plate").unwrap(),
    );
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let stores = engine.stores_mut();
    let (dock, hold) = (stores.add_inventory().unwrap(), stores.add_inventory().unwrap());
    for (place, amount) in [(dock, 60), (hold, 10)] {
        stores.open(place, ore, u64::MAX, amount).unwrap();
        stores.open(place, plate, u64::MAX, 0).unwrap();
    }
    stores.limit_space(hold, 20).unwrap();
    let recipe = catalog.recipe("space:roll").unwrap().clone();
    let machines = [(); 2].map(|()| engine.add_machine(recipe.clone(), dock, dock));
    engine.set_power_limit(Power::from_watts(1_500));
    let melt = Recipe {
        inputs: vec![(plate, 1)],
        outputs: vec![(ore, 1)],
        ..recipe.clone()
    };
    let source = engine
        .add_source(Source {
            random: Random::named(9, "dock"),
            shortest: SimDuration::from_secs(5).unwrap(),
            longest: SimDuration::from_secs(40).unwrap(),
            to: dock,
            lots: vec![Lot {
                resource: ore,
                least: 1,
                most: 6,
                weight: 1,
            }],
        })
        .unwrap();
    let battery = engine.add_battery(Battery {
        capacity: Energy::from_joules(20_000),
        charge: Energy::from_joules(9_000),
        recharge: Power::default(),
    });
    engine.set_battery(machines[1], Some(battery)).unwrap();
    let maintenance = Maintenance {
        limit: std::num::NonZeroU64::new(3).unwrap(),
        wear: 0,
        recipe: catalog.recipe("space:roll").unwrap().clone(),
        repair: None,
        from: dock,
        to: dock,
    };
    engine.set_maintenance(machines[0], Some(maintenance)).unwrap();
    engine
        .register(SystemId(3), SimDuration::from_secs(20).unwrap())
        .unwrap();
    World {
        recorder: Recorder::new(engine),
        dock,
        hold,
        machines,
        battery,
        source,
        recipes: [recipe, melt],
        ore,
        plate,
    }
}

fn seconds(value: u64) -> SimTime {
    SimTime(value * SECOND)
}

fn run(recorder: &mut Recorder, second: u64, log: &mut Log) {
    recorder
        .run_until(seconds(second), |at, event| log.push((at, event)))
        .unwrap();
}

fn replayed(journal: &Journal) -> (Engine, Log) {
    let mut log = Log::new();
    let engine = journal.replay(|at, event| log.push((at, event))).unwrap();
    (engine, log)
}

fn reload(journal: &Journal) -> Journal {
    Journal::load(&journal.save(&base()).unwrap(), &base()).unwrap()
}

/// Joue une partie de 400 s avec des demandes de toutes sortes, souvent refusées.
fn play(world: &mut World, seed: u64, mut between: impl FnMut(&mut Recorder)) -> Log {
    let (mut state, mut log) = (seed, Log::new());
    let mut draw = |bound: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % bound
    };
    let mut meetings: Vec<AppointmentId> = Vec::new();
    for now in 0..400 {
        for _ in 0..draw(3) {
            let at = seconds(now + draw(12)); // parfois la date courante, déjà close
            let machine = world.machines[draw(2) as usize];
            let (ore, plate) = (
                Line::new(world.dock, world.ore, draw(8)),
                Line::new(world.hold, world.plate, draw(4)),
            );
            let command = match draw(14) {
                0 => Command::SetMachine(machine, draw(3) > 0),
                1 => Command::SetPriority(machine, draw(3) as u32),
                2 => Command::SetKeepInputs(machine, draw(2) == 0),
                3 => Command::SetCycles {
                    machine,
                    cycles: (draw(2) == 0).then_some(draw(5)),
                },
                4 => Command::SetEnabled(SystemId(3 + draw(2)), draw(2) == 0),
                5 => Command::Transfer(Line::new(world.hold, world.ore, draw(8)), world.dock),
                6 => Command::TransferAll(vec![(plate, world.dock), (ore, world.hold)]),
                7 => {
                    meetings.extend(world.recorder.schedule(at));
                    continue;
                }
                8 if !meetings.is_empty() => {
                    let id = meetings[draw(meetings.len() as u64) as usize];
                    world.recorder.cancel(id);
                    continue;
                }
                10 => Command::Maintain(machine),
                12 => Command::SetSource(world.source, draw(2) == 0),
                11 => Command::SetRecipe {
                    machine,
                    recipe: world.recipes[draw(2) as usize].clone(),
                    from: [world.dock, world.hold][draw(2) as usize],
                    to: world.dock,
                },
                9 => Command::SetRecharge(world.battery, Power::from_milliwatts(draw(900_000))),
                _ => Command::Transfer(Line::new(world.dock, world.plate, draw(3)), world.hold),
            };
            let _ = world.recorder.submit(at, command);
        }
        if draw(3) > 0 {
            run(&mut world.recorder, now + 1, &mut log);
        } else {
            // Une avance nulle, puis la suite en deux morceaux.
            run(&mut world.recorder, now, &mut log);
            let half = SimTime(seconds(now).0 + SECOND / 3);
            world
                .recorder
                .run_until(half, |at, event| log.push((at, event)))
                .unwrap();
            run(&mut world.recorder, now + 1, &mut log);
        }
        between(&mut world.recorder);
    }
    log
}

#[test]
fn a_replay_gives_the_same_world_and_the_same_events() {
    for seed in 1..=20 {
        let mut world = world();
        let log = play(&mut world, seed, |_| {});
        let journal = world.recorder.journal();
        assert!(
            journal
                .entries()
                .iter()
                .any(|entry| matches!(entry.answer, Answer::Refused(_)))
        );
        for journal in [journal, &reload(journal)] {
            let (engine, events) = replayed(journal);
            assert_eq!(engine, *world.recorder.engine(), "seed {seed}");
            assert_eq!(events, log, "seed {seed}");
        }
    }
}

/// La partie et son journal sont enregistrés puis relus toutes les sept secondes.
#[test]
fn a_resumed_game_keeps_the_same_journal() {
    let mut witness = world();
    let log = play(&mut witness, 5, |_| {});
    let mut resumed = world();
    let mut count = 0;
    let same = play(&mut resumed, 5, |recorder| {
        count += 1;
        if count % 7 != 0 {
            return;
        }
        let (engine, journal) = recorder.clone().into_parts();
        let text = sim_persistence::save(&engine, &base(), "").unwrap();
        let engine = sim_persistence::load(&text, &base()).unwrap().engine;
        *recorder = Recorder::continue_from(engine, reload(&journal)).unwrap();
    });
    assert_eq!(same, log);
    assert_eq!(resumed.recorder, witness.recorder);
}

/// Essai demandé : une arrivée déplacée de 10 à 12 s n'a lieu qu'une fois.
#[test]
fn a_moved_arrival_happens_once_in_every_version_of_the_game() {
    let mut world = world();
    let mut log = Log::new();
    let arrival = world.recorder.schedule(seconds(10)).unwrap();
    run(&mut world.recorder, 9, &mut log);
    assert!(world.recorder.cancel(arrival));
    let moved = world.recorder.schedule(seconds(12)).unwrap();
    run(&mut world.recorder, 12, &mut log);
    assert_eq!(world.recorder.schedule(seconds(12)), Err(Error::ClosedTime));
    let (_, events) = replayed(&reload(world.recorder.journal()));
    let arrivals: Vec<_> = events
        .iter()
        .filter(|(_, event)| matches!(event, Event::Due(_)))
        .collect();
    assert_eq!(arrivals, [&(seconds(12), Event::Due(moved))]);
    assert_eq!(events, log);
}

#[test]
fn a_replay_can_stop_at_any_date() {
    let mut world = world();
    let mut steps = Vec::new();
    play(&mut world, 9, |recorder| steps.push(recorder.engine().clone()));
    let journal = world.recorder.journal();
    assert_eq!(journal.date(), seconds(400));
    for engine in steps.iter().step_by(37) {
        // Les demandes reçues à cette date précise font partie du rejeu.
        let found = journal.replay_until(engine.now(), |_, _| {}).unwrap();
        let mut expected = engine.clone();
        for entry in journal
            .entries()
            .iter()
            .filter(|entry| entry.received == engine.now())
        {
            match &entry.request {
                sim_replay::Request::Submit { at, command } => {
                    let _ = expected.submit(*at, command.clone());
                }
                sim_replay::Request::Schedule(at) => {
                    let _ = expected.schedule(*at);
                }
                sim_replay::Request::Cancel(id) => {
                    expected.cancel(*id);
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(found.same_world(&expected), "{:?}", engine.now());
    }
    let last = journal.replay_until(SimTime(u64::MAX), |_, _| {}).unwrap();
    assert_eq!(last, *world.recorder.engine());
}

/// La vitesse, la pause et les pas viennent du joueur : ils ne changent pas le monde.
#[test]
fn real_time_does_not_change_the_world() {
    let mut world = world();
    let recorder = &mut world.recorder;
    let mut log = Log::new();
    let speed = |value| NonZeroU32::new(value).unwrap();
    recorder.set_speed(speed(7), speed(3));
    for _ in 0..30 {
        recorder
            .drive(Duration::from_millis(333), |at, event| log.push((at, event)))
            .unwrap();
    }
    recorder.pause();
    let date = recorder.engine().now();
    recorder.drive(Duration::from_secs(9), |_, _| panic!()).unwrap();
    recorder.run_until(seconds(500), |_, _| panic!()).unwrap();
    assert_eq!(recorder.journal().date(), date);
    recorder.schedule(seconds(100)).unwrap();
    recorder.step(|at, event| log.push((at, event))).unwrap();
    assert!(recorder.journal().date() > date);

    let (engine, events) = replayed(recorder.journal());
    assert_eq!(events, log);
    assert_ne!(engine, *recorder.engine());
    assert!(engine.same_world(recorder.engine()));
    recorder.resume();
    run(recorder, 120, &mut log);
    assert!(!engine.same_world(recorder.engine()));
    assert_eq!(replayed(recorder.journal()).1, log);
}

#[test]
fn a_game_that_has_not_advanced_replays_too() {
    let mut world = world();
    world.recorder.schedule(seconds(4)).unwrap();
    let journal = reload(world.recorder.journal());
    assert_eq!(journal.date(), SimTime(0));
    let (engine, events) = replayed(&journal);
    assert_eq!((engine, events.len()), (world.recorder.engine().clone(), 0));
    // Une avance nulle suffit à faire partir les machines.
    run(&mut world.recorder, 0, &mut Log::new());
    let (engine, events) = replayed(&reload(world.recorder.journal()));
    assert_eq!(engine, *world.recorder.engine());
    assert!(!events.is_empty());
}

#[test]
fn a_changed_answer_is_reported_with_its_place() {
    let mut world = world();
    run(&mut world.recorder, 3, &mut Log::new());
    world.recorder.schedule(seconds(5)).unwrap();
    let _ = world.recorder.schedule(seconds(2));
    let text = world.recorder.journal().save(&base()).unwrap();
    let changed = text.replace("Refused = \"ClosedTime\"", "Refused = \"Running\"");
    assert_ne!(text, changed);
    let journal = Journal::load(&changed, &base()).unwrap();
    let found = journal.replay(|_, _| {}).unwrap_err();
    assert_eq!(
        found,
        Divergence::Answer {
            index: 1,
            received: seconds(3),
            expected: Answer::Refused(Error::Running),
            found: Answer::Refused(Error::ClosedTime),
        }
    );
    let texts = Translations::new("en", LOCALES.iter().copied()).unwrap();
    assert_eq!(texts.problems(), []);
    let events = Divergence::Events {
        after: SimTime(0),
        until: SimTime(1),
    };
    for divergence in [found, events] {
        assert_ne!(texts.text("fr", divergence.key(), &[]), divergence.key());
        assert!(divergence.to_string().starts_with(divergence.key()));
    }
}

#[test]
fn a_larger_catalogue_still_replays_the_journal() {
    let mut world = world();
    play(&mut world, 3, |_| {});
    let text = world.recorder.journal().save(&base()).unwrap();
    let larger = catalog("schema_version = 1\n[[resources]]\nid = \"space:ice\"\nunit = \"piece\"");
    assert_ne!(larger.resource_id("space:ore"), base().resource_id("space:ore"));
    let journal = Journal::load(&text, &larger).unwrap();
    assert!(journal.replay(|_, _| {}).is_ok());
    assert_eq!(journal.save(&larger).unwrap().len(), text.len());

    let empty = Catalog::load([("a.toml", "schema_version = 1")]).unwrap();
    assert!(matches!(
        world.recorder.journal().save(&empty),
        Err(FileError::UnnamedResource(_))
    ));
    assert!(matches!(
        Journal::load(&text, &empty),
        Err(FileError::UnknownResource(_))
    ));
}

#[test]
fn damaged_journals_are_refused() {
    let mut world = world();
    let line = Line::new(world.dock, world.ore, 1);
    world
        .recorder
        .submit(seconds(2), Command::Transfer(line, world.hold))
        .unwrap();
    run(&mut world.recorder, 5, &mut Log::new());
    world.recorder.schedule(seconds(9)).unwrap();
    run(&mut world.recorder, 6, &mut Log::new());
    let text = world.recorder.journal().save(&base()).unwrap();
    assert!(Journal::load(&text, &base()).is_ok());
    assert_eq!(
        Journal::load(
            &text.replacen("schema_version = 3", "schema_version = 4", 1),
            &base()
        ),
        Err(FileError::Version(4))
    );
    let resource = text.find("[[resources]]").unwrap();
    let entries = text.find("[[entries]]").unwrap();
    let list = &text[resource..entries];
    for (what, damaged) in [
        ("cut", text[..text.len() / 2].to_owned()),
        ("no end", text.replace("[end]\ncomplete = true", "")),
        (
            "incomplete",
            text.replace("[end]\ncomplete = true", "[end]\ncomplete = false"),
        ),
        ("unknown field", format!("colour = 1\n{text}")),
        ("dates", text.replace("until = 6000000000", "until = 4000000000")),
        ("start", text.replacen("now = 0", "now = 7000000000", 1)),
        (
            "trace",
            text.replace("marks = []", "marks = [{ at = 1, digest = 1 }]"),
        ),
        ("twice", text.replace(list, &format!("{list}{list}"))),
        (
            "unlisted",
            text.replace(list, "")
                .replacen("until", "resources = []\nuntil", 1),
        ),
    ] {
        assert_ne!(damaged, text, "{what}");
        assert!(
            matches!(Journal::load(&damaged, &base()), Err(FileError::Invalid(_))),
            "{what}"
        );
    }
    let (_, journal) = world.recorder.into_parts();
    assert!(Recorder::continue_from(Engine::new(SimDuration::from_secs(1).unwrap()), journal).is_none());
}

/// Une partie longue, assez pour plusieurs groupes d'événements.
fn long_game(extra: Option<u64>) -> Recorder {
    let mut world = world();
    let mut log = Log::new();
    for second in 0..2_000 {
        world.recorder.schedule(seconds(second + 1)).unwrap();
        if extra == Some(second) {
            world
                .recorder
                .submit(seconds(second + 5), Command::SetEnabled(SystemId(3), false))
                .unwrap();
        }
        run(&mut world.recorder, second + 1, &mut log);
    }
    world.recorder
}

/// Comme si les règles avaient changé : le départ diffère, mais pas les réponses.
#[test]
fn different_events_are_located_between_two_dates() {
    let game = long_game(None);
    let text = game.journal().save(&base()).unwrap();
    // Le système 3 passe de 20 à 21 s : premier écart à 20 s, dans le premier groupe.
    let changed = text
        .replacen("period = 20000000000", "period = 21000000000", 1)
        .replacen("at = 20000000000", "at = 21000000000", 1);
    assert_ne!(changed, text);
    let found = Journal::load(&changed, &base())
        .unwrap()
        .replay(|_, _| {})
        .unwrap_err();
    let Divergence::Events { after, until } = found else {
        panic!("{found:?}");
    };
    assert_eq!(after, SimTime(0));
    assert!(seconds(20) <= until && until < seconds(400), "{until:?}");

    // Un écart dans les derniers événements, après le dernier groupe complet.
    let tail = text.find("[trace]").unwrap();
    let digest = text[tail..].find("digest = ").unwrap() + tail + "digest = ".len();
    let end = text[digest..].find('\n').unwrap() + digest;
    let changed = format!("{}1{}", &text[..digest], &text[end..]);
    let found = Journal::load(&changed, &base())
        .unwrap()
        .replay(|_, _| {})
        .unwrap_err();
    let Divergence::Events { after, until } = found else {
        panic!("{found:?}");
    };
    assert!(seconds(1_600) < after && after < until, "{after:?}");
    assert_eq!(until, seconds(2_000));
    // Avant cette fin, le rejeu partiel reste juste.
    let journal = Journal::load(&changed, &base()).unwrap();
    assert!(journal.replay_until(seconds(1_500), |_, _| {}).is_ok());
}

#[test]
fn the_first_difference_between_two_games_is_exact() {
    let (left, right) = (long_game(None), long_game(Some(700)));
    let (left, right) = (left.journal(), right.journal());
    assert_eq!(left.first_difference(left), Ok(None));
    // La demande est reçue à 700 s, et agit à 705 s.
    assert_eq!(left.first_difference(right), Ok(Some(seconds(700))));
    assert_eq!(right.first_difference(left), Ok(Some(seconds(700))));
    let world = |journal: &Journal, second| journal.replay_until(seconds(second), |_, _| {}).unwrap();
    assert!(world(left, 699).same_world(&world(right, 699)));
    assert!(!world(left, 700).same_world(&world(right, 700)));
}

#[test]
fn a_shorter_game_is_compared_on_the_common_part() {
    let mut short = world();
    let mut long = world();
    run(&mut short.recorder, 30, &mut Log::new());
    run(&mut long.recorder, 90, &mut Log::new());
    let difference = |a: &World, b: &World| a.recorder.journal().first_difference(b.recorder.journal());
    assert_eq!(difference(&short, &long), Ok(None));
    long.recorder.schedule(seconds(95)).unwrap();
    assert_eq!(difference(&long, &short), Ok(None));
    short.recorder.schedule(seconds(31)).unwrap();
    assert_eq!(difference(&long, &short), Ok(Some(seconds(30))));
    // Deux départs différents.
    let other = Recorder::new(Engine::new(SimDuration::from_secs(1).unwrap()));
    assert_eq!(
        long.recorder.journal().first_difference(other.journal()),
        Ok(Some(SimTime(0)))
    );
}

fn care(world: &World) -> Maintenance {
    Maintenance {
        limit: std::num::NonZeroU64::new(2).unwrap(),
        wear: 1,
        recipe: world.recipes[0].clone(),
        repair: Some(world.recipes[1].clone()),
        from: world.dock,
        to: world.dock,
    }
}

/// Une machine achetée en cours de partie, avec son lieu, sa batterie et son entretien.
#[test]
fn a_machine_bought_during_the_game_is_replayed() {
    let mut world = world();
    let mut log = Log::new();
    run(&mut world.recorder, 30, &mut log);
    let maintenance = care(&world);
    let recorder = &mut world.recorder;
    let yard = recorder.add_inventory().unwrap();
    recorder.open(yard, world.ore, u64::MAX, 40).unwrap();
    recorder.open(yard, world.plate, 50, 0).unwrap();
    recorder.set_unit_space(yard, world.plate, 2).unwrap();
    recorder.limit_space(yard, 90).unwrap();
    let robot = recorder.add_machine(world.recipes[0].clone(), yard, yard);
    let battery = recorder.add_battery(Battery {
        capacity: Energy::from_joules(50_000),
        charge: Energy::from_joules(20_000),
        recharge: Power::from_milliwatts(400_000),
    });
    recorder.set_battery(robot, Some(battery)).unwrap();
    recorder.set_maintenance(robot, Some(maintenance)).unwrap();
    recorder.set_priority(robot, 2).unwrap();
    recorder.set_keep_inputs(robot, true).unwrap();
    recorder.set_cycles(robot, Some(0)).unwrap();
    // À vendre : elle attend, puis l'achat la met au travail.
    run(recorder, 60, &mut log);
    let started = (seconds(61), Event::Started(robot));
    assert!(!log.iter().any(|(_, event)| *event == started.1));
    recorder
        .submit(
            seconds(61),
            Command::SetCycles {
                machine: robot,
                cycles: None,
            },
        )
        .unwrap();
    run(recorder, 200, &mut log);
    assert!(log.contains(&started));
    assert!(log.iter().any(|(_, event)| *event == Event::Finished(robot)));

    for journal in [recorder.journal(), &reload(recorder.journal())] {
        let (engine, events) = replayed(journal);
        assert_eq!(events, log);
        assert_eq!(engine, *recorder.engine());
    }
}

/// Une avance nulle fait démarrer une machine : sa place entre deux ajouts compte.
#[test]
fn the_order_of_additions_and_still_advances_is_kept() {
    for date in [0, 30] {
        let mut world = world();
        let mut log = Log::new();
        if date > 0 {
            run(&mut world.recorder, date, &mut log);
        }
        let recorder = &mut world.recorder;
        let yard = recorder.add_inventory().unwrap();
        recorder.open(yard, world.plate, 9, 0).unwrap();
        recorder.open(yard, world.ore, 9, 2).unwrap();
        let recipe = Recipe {
            power: Power::default(),
            ..world.recipes[0].clone()
        };
        let first = recorder.add_machine(recipe.clone(), yard, yard);
        run(recorder, date, &mut log);
        // Plus prioritaire, mais arrivée après le départ de la première.
        let second = recorder.add_machine(recipe, yard, yard);
        recorder.set_priority(second, 0).unwrap();
        recorder.set_priority(first, 5).unwrap();
        // Rien n'a encore démarré : le rejeu ne doit pas aller plus loin.
        let (engine, events) = replayed(&reload(recorder.journal()));
        assert_eq!((&engine, &events), (recorder.engine(), &log));

        run(recorder, date, &mut log);
        run(recorder, date, &mut log);
        assert!(log.contains(&(seconds(date), Event::Started(first))));
        assert!(
            log.iter()
                .any(|(_, event)| matches!(event, Event::Blocked(id, _) if *id == second))
        );
        let advances = |journal: &Journal| {
            let entries = journal.entries().iter();
            entries.filter(|entry| entry.request == Request::Advance).count()
        };
        // La troisième avance n'a rien pu changer.
        assert_eq!(advances(recorder.journal()), 2);
        run(recorder, date + 20, &mut log);
        let (engine, events) = replayed(&reload(recorder.journal()));
        assert_eq!((&engine, &events), (recorder.engine(), &log));
    }
}

/// Ajouts tirés au hasard au milieu d'une partie, avec sauvegarde et reprise.
#[test]
fn random_additions_are_replayed() {
    for seed in 1..=20 {
        let mut world = world();
        let maintenance = care(&world);
        let (ore, plate, dock, recipes) = (world.ore, world.plate, world.dock, world.recipes.clone());
        let mut random = Random::named(seed, "additions");
        let (mut places, mut machines) = (vec![dock], world.machines.to_vec());
        let mut batteries = vec![world.battery];
        let log = play(&mut world, seed, |recorder| {
            for _ in 0..random.between(0, 2) {
                let mut pick = |length: usize| random.between(0, length as u64 - 1) as usize;
                let (place, machine) = (places[pick(places.len())], machines[pick(machines.len())]);
                let battery = batteries[pick(batteries.len())];
                let value = pick(30) as u64;
                match pick(11) {
                    0 => places.push(recorder.add_inventory().unwrap()),
                    1 | 2 => drop(recorder.open(place, [ore, plate][pick(2)], 20, value)),
                    3 => drop(recorder.limit_space(place, 200 + value)),
                    4 => drop(recorder.set_unit_space(place, plate, value % 4)),
                    5 => machines.push(recorder.add_machine(recipes[pick(2)].clone(), place, dock)),
                    6 => batteries.push(recorder.add_battery(Battery {
                        capacity: Energy::from_joules(30_000),
                        charge: Energy::from_joules(value * 1_000),
                        recharge: Power::from_milliwatts(value * 10_000),
                    })),
                    7 => recorder
                        .set_battery(machine, value.is_multiple_of(2).then_some(battery))
                        .unwrap(),
                    8 => {
                        // Refusé pendant un entretien.
                        let care = (!value.is_multiple_of(3)).then(|| maintenance.clone());
                        let _ = recorder.set_maintenance(machine, care);
                    }
                    9 => recorder
                        .set_cycles(machine, value.is_multiple_of(2).then_some(value))
                        .unwrap(),
                    _ => {
                        recorder.set_priority(machine, value as u32 % 3).unwrap();
                        recorder
                            .set_keep_inputs(machine, value.is_multiple_of(2))
                            .unwrap();
                    }
                }
            }
            if random.between(0, 19) == 0 {
                let (engine, journal) = recorder.clone().into_parts();
                let text = sim_persistence::save(&engine, &base(), "").unwrap();
                let engine = sim_persistence::load(&text, &base()).unwrap().engine;
                *recorder = Recorder::continue_from(engine, reload(&journal)).unwrap();
            }
        });
        assert!(places.len() > 1 && machines.len() > 2 && batteries.len() > 1);
        let (engine, events) = replayed(&reload(world.recorder.journal()));
        assert_eq!(events, log, "seed {seed}");
        assert_eq!(engine, *world.recorder.engine(), "seed {seed}");
    }
}

/// Les refus sont notés, et leurs ressources suivent un catalogue qui grandit.
#[test]
fn refused_additions_are_noted_and_follow_the_catalogue() {
    let mut world = world();
    let before = world.recorder.engine().stores().clone();
    let refusal = Refusal::AlreadyStored(world.dock, world.ore);
    assert_eq!(world.recorder.open(world.dock, world.ore, 5, 0), Err(refusal));
    assert!(matches!(
        world.recorder.limit_space(world.dock, 1),
        Err(Refusal::NotEnoughSpace { .. })
    ));
    assert_eq!(world.recorder.engine().stores(), &before);
    // Une machine et une batterie d'une autre partie, inconnues ici.
    let mut other = Engine::new(SimDuration::from_secs(1).unwrap());
    let unknown = [(); 3].map(|()| other.add_machine(world.recipes[0].clone(), world.dock, world.dock))[2];
    let empty = Battery {
        capacity: Energy::default(),
        charge: Energy::default(),
        recharge: Power::default(),
    };
    let absent = [(); 2].map(|()| other.add_battery(empty))[1];
    let recorder = &mut world.recorder;
    assert_eq!(
        recorder.set_battery(world.machines[0], Some(absent)),
        Err(Error::UnknownBattery)
    );
    for refused in [
        recorder.set_battery(unknown, None),
        recorder.set_maintenance(unknown, None),
        recorder.set_cycles(unknown, None),
        recorder.set_priority(unknown, 1),
        recorder.set_keep_inputs(unknown, true),
    ] {
        assert_eq!(refused, Err(Error::UnknownMachine));
    }
    assert_eq!(recorder.journal().entries().len(), 8);
    let maintenance = care(&world);
    world
        .recorder
        .set_maintenance(world.machines[1], Some(maintenance))
        .unwrap();
    run(&mut world.recorder, 50, &mut Log::new());

    let larger = catalog("schema_version = 1\n[[resources]]\nid = \"space:ice\"\nunit = \"piece\"");
    let text = world.recorder.journal().save(&base()).unwrap();
    let journal = Journal::load(&text, &larger).unwrap();
    let ore = larger.resource_id("space:ore").unwrap();
    assert_ne!(ore, world.ore);
    assert_eq!(
        journal.entries()[0].answer,
        Answer::StockRefused(Refusal::AlreadyStored(world.dock, ore))
    );
    assert!(journal.replay(|_, _| {}).is_ok());
}

/// Une avance nulle n'est pas une décision de la partie.
#[test]
fn a_still_advance_is_not_a_difference() {
    let (mut left, mut right) = (world(), world());
    run(&mut left.recorder, 0, &mut Log::new());
    for world in [&mut left, &mut right] {
        run(&mut world.recorder, 20, &mut Log::new());
    }
    let (left, right) = (left.recorder.journal(), right.recorder.journal());
    assert_ne!(left.entries(), right.entries());
    assert_eq!(left.first_difference(right), Ok(None));
}

/// La version 2 ne notait pas les avances nulles.
#[test]
fn journals_of_the_previous_format_still_load() {
    for last in [0, 20] {
        let mut world = world();
        world.recorder.schedule(seconds(9)).unwrap();
        run(&mut world.recorder, last, &mut Log::new());
        let text = world.recorder.journal().save(&base()).unwrap();
        let mut old = text.replacen("schema_version = 3", "schema_version = 2", 1);
        if let Some(from) = old
            .rfind("[[entries]]")
            .filter(|from| old[*from..].contains("\"Advance\""))
        {
            let to = old.find("[trace]").unwrap();
            old.replace_range(from..to, "");
        }
        assert!(!old.contains("\"Advance\""));
        let journal = Journal::load(&old, &base()).unwrap();
        assert_eq!(journal.replay(|_, _| {}).unwrap(), *world.recorder.engine());
    }
}

/// Circuit ajouté en cours de partie, puis privé de la moitié de son refroidissement.
#[test]
fn a_heat_circuit_added_during_the_game_is_replayed() {
    let mut world = world();
    let mut log = Log::new();
    run(&mut world.recorder, 20, &mut log);
    let cooling = |watts| {
        vec![CoolingStep {
            from: Energy::from_joules(10),
            power: Power::from_watts(watts).unwrap(),
        }]
    };
    let circuit = |cooling| Circuit {
        heat: Energy::from_joules(50),
        load: Power::from_milliwatts(1),
        cooling,
        alert: Some(Energy::from_joules(2_000)),
    };
    let recorder = &mut world.recorder;
    let wrong = [cooling(5), cooling(4)].concat();
    assert_eq!(recorder.add_circuit(circuit(wrong)), Err(Error::InvalidCooling));
    let id = recorder.add_circuit(circuit(cooling(800))).unwrap();
    let link = HeatLink {
        circuit: id,
        limit: Some(Energy::from_joules(1_500)),
    };
    let robot = recorder.add_machine(world.recipes[0].clone(), world.dock, world.dock);
    recorder.set_circuit(robot, Some(link)).unwrap();
    recorder.set_circuit(world.machines[1], Some(link)).unwrap();
    recorder.set_circuit(world.machines[1], None).unwrap();
    let change = Command::SetCooling {
        circuit: id,
        cooling: cooling(400),
    };
    recorder.submit(seconds(24), change).unwrap();
    recorder
        .submit(
            seconds(60),
            Command::SetHeatLoad(id, Power::from_watts(30).unwrap()),
        )
        .unwrap();
    run(recorder, 200, &mut log);
    assert!(log.iter().any(|(_, event)| *event == Event::Overheated(id)));
    assert!(log.iter().any(|(_, event)| *event == Event::Cooled(id)));
    let (engine, events) = replayed(&reload(recorder.journal()));
    assert_eq!(events, log);
    assert_eq!(engine, *recorder.engine());
}

/// Robot acheté en cours de partie, rechargé par le réacteur, qui faiblit ensuite.
#[test]
fn a_shared_recharge_is_replayed() {
    let mut world = world();
    let mut log = Log::new();
    run(&mut world.recorder, 20, &mut log);
    let recorder = &mut world.recorder;
    let battery = recorder.add_battery(Battery {
        capacity: Energy::from_joules(9_000),
        charge: Energy::default(),
        recharge: Power::from_milliwatts(700_001),
    });
    recorder.set_recharge_priority(battery, Some(1)).unwrap();
    recorder.set_recharge_priority(world.battery, Some(0)).unwrap();
    recorder.set_recharge_priority(world.battery, None).unwrap();
    for (second, limit) in [(40, Power::from_watts(900)), (70, None)] {
        let command = Command::SetPowerLimit { limit };
        recorder.submit(seconds(second), command).unwrap();
    }
    let command = Command::SetRechargePriority {
        battery,
        priority: None,
    };
    recorder.submit(seconds(90), command).unwrap();
    run(recorder, 120, &mut log);
    assert!(recorder.engine().battery(battery).unwrap().charge > Energy::from_joules(1_000));
    let (engine, events) = replayed(&reload(recorder.journal()));
    assert_eq!(events, log);
    assert_eq!(engine, *recorder.engine());
}

/// Marché ouvert en cours de partie : le rejeu ne paie pas deux fois.
#[test]
fn a_market_is_replayed() {
    let mut world = world();
    let mut log = Log::new();
    run(&mut world.recorder, 20, &mut log);
    let recorder = &mut world.recorder;
    let [port, ship] = [(100, 94, 720), (100, 30, 0)].map(|(capacity, ore, plates)| {
        let id = recorder.add_inventory().unwrap();
        recorder.open(id, world.ore, capacity, ore).unwrap();
        recorder.open(id, world.plate, 5_000, plates).unwrap();
        id
    });
    let market = Market {
        place: port,
        resource: world.ore,
        till: port,
        money: world.plate,
        lot: 1.try_into().unwrap(),
        prices: Prices {
            buys: vec![PriceStep { from: 0, price: 120 }],
            sells: Vec::new(),
        },
    };
    let wrong = Market {
        money: world.ore,
        ..market.clone()
    };
    assert_eq!(recorder.add_market(wrong), Err(Error::InvalidMarket));
    let market = recorder.add_market(market).unwrap();
    for second in [30, 31] {
        let trade = Trade {
            market,
            side: Side::Sell,
            amount: 15,
            limit: Some(100),
            goods: ship,
            purse: ship,
            whole: false,
        };
        recorder.submit(seconds(second), Command::Trade(trade)).unwrap();
    }
    run(recorder, 60, &mut log);
    let paid = recorder.engine().stores().balance(ship, world.plate).unwrap();
    assert_eq!(paid.total, 720);
    let (engine, events) = replayed(&reload(recorder.journal()));
    assert_eq!(events, log);
    assert_eq!(engine, *recorder.engine());
}

#[test]
fn observations_are_replayed() {
    let mut world = world();
    let mut log = Log::new();
    run(&mut world.recorder, 20, &mut log);
    let recorder = &mut world.recorder;
    let captain = recorder.add_observer();
    let stock = Subject::Stock {
        place: world.dock,
        resource: world.ore,
    };
    let unknown = Subject::Stock {
        place: recorder.add_inventory().unwrap(),
        resource: world.ore,
    };
    assert_eq!(recorder.observe(captain, unknown, None), Err(Error::UnknownStock));
    recorder
        .observe(captain, stock, SimDuration::from_secs(30))
        .unwrap();
    for subject in [stock, Subject::Machine(world.machines[0])] {
        let command = Command::Observe {
            observer: captain,
            subject,
            delay: SimDuration::from_secs(7),
        };
        recorder.submit(seconds(25), command).unwrap();
    }
    run(recorder, 40, &mut log);
    // Un message est encore en route quand la partie est enregistrée.
    let (engine, events) = replayed(&reload(recorder.journal()));
    assert_eq!(events, log);
    assert_eq!(engine, *recorder.engine());
    assert_eq!(engine.known(captain, stock).unwrap().sent, seconds(25));
    run(recorder, 60, &mut log);
    let (engine, events) = replayed(recorder.journal());
    assert_eq!(events, log);
    assert_eq!(engine.observations(captain).count(), 2);
}

#[test]
fn watched_levels_and_capacities_are_replayed() {
    let mut world = world();
    let mut log = Log::new();
    run(&mut world.recorder, 20, &mut log);
    let recorder = &mut world.recorder;
    let ore = |below| Alarm::Stock {
        place: world.dock,
        resource: world.ore,
        below,
    };
    let alarm = recorder.add_alarm(ore(40)).unwrap();
    let battery = world.battery;
    let charge = Alarm::Battery {
        battery,
        below: Energy::from_joules(5_000),
    };
    recorder.add_alarm(charge).unwrap();
    let unknown = Alarm::Stock {
        place: recorder.add_inventory().unwrap(),
        resource: world.ore,
        below: 1,
    };
    assert_eq!(recorder.add_alarm(unknown), Err(Error::UnknownStock));
    recorder.set_alarm(alarm, ore(1_000)).unwrap();
    // Sans changement de date, l'avance donne déjà le signal.
    run(recorder, 20, &mut log);
    assert_eq!(log.last(), Some(&(seconds(20), Event::LevelLow(alarm, true))));
    recorder.set_alarm(alarm, ore(10)).unwrap();
    recorder.set_capacity(world.hold, world.ore, 15).unwrap();
    assert!(recorder.set_capacity(world.hold, world.ore, 1).is_err());
    recorder
        .set_battery_capacity(battery, Energy::from_joules(12_000))
        .unwrap();
    for (second, command) in [
        (22, Command::SetRecharge(battery, Power::from_watts(700).unwrap())),
        (
            30,
            Command::SetBattery {
                machine: world.machines[0],
                battery: Some(battery),
            },
        ),
        (
            35,
            Command::SetBattery {
                machine: world.machines[1],
                battery: None,
            },
        ),
        (
            40,
            Command::SetBatteryCapacity(battery, Energy::from_joules(20_000)),
        ),
        (
            41,
            Command::SetCapacity {
                place: world.hold,
                resource: world.ore,
                capacity: 2,
            },
        ),
        (
            42,
            Command::SetCapacity {
                place: world.hold,
                resource: world.ore,
                capacity: 50,
            },
        ),
        (
            43,
            Command::LimitSpace {
                place: world.hold,
                capacity: 60,
            },
        ),
        (44, Command::SetAlarm(alarm, ore(50))),
    ] {
        recorder.submit(seconds(second), command).unwrap();
    }
    run(recorder, 90, &mut log);
    let (engine, events) = replayed(&reload(recorder.journal()));
    assert_eq!(events, log);
    assert_eq!(engine, *recorder.engine());
    assert_eq!(engine.stores().space(world.hold).unwrap().capacity, 60);
}

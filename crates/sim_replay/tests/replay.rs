//! Une partie rejouée donne le même monde et les mêmes événements que l'originale.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroU32;
use std::time::Duration;

use sim_content::Catalog;
use sim_engine::{
    AppointmentId, Command, Engine, Error, Event, Lot, Random, SimDuration, SimTime, Source, SourceId,
    SystemId,
};
use sim_industry::{Battery, BatteryId, MachineId, Maintenance, Recipe};
use sim_localization::Translations;
use sim_persistence::Error as FileError;
use sim_replay::{Answer, Divergence, Journal, LOCALES, Recorder};
use sim_resources::{InventoryId, Line, ResourceId};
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
            &text.replacen("schema_version = 2", "schema_version = 3", 1),
            &base()
        ),
        Err(FileError::Version(3))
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

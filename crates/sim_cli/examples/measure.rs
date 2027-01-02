//! Mesures de temps d'un monde synthétique. Lancer plutôt `scripts/measure.sh`.
//!
//! Arguments : `systems` ou `machines`, le nombre d'objets, puis `together`
//! (toutes les échéances à la même date) ou `spread` (toutes différentes).
#![allow(clippy::unwrap_used)]

use std::hint::black_box;
use std::time::Instant;

use simwright::content::Catalog;
use simwright::engine::{Engine, SimDuration, SimTime, SystemId};
use simwright::industry::Recipe;
use simwright::persistence::{load, save, write_file};
use simwright::units::Power;

const PERIOD: u64 = 10_000_000_000;
const REPEATS: usize = 10;
const CONTENT: &str = "schema_version = 1\n[[resources]]\nid = \"test:part\"\nunit = \"piece\"";

/// Médiane, minimum et maximum de dix essais, en microsecondes, après un essai à blanc.
fn time<T>(mut prepare: impl FnMut() -> T, mut work: impl FnMut(&mut T)) -> [f64; 3] {
    let mut times: Vec<f64> = (0..=REPEATS)
        .map(|_| {
            let mut input = prepare();
            let start = Instant::now();
            work(&mut input);
            start.elapsed().as_secs_f64() * 1e6
        })
        .skip(1)
        .collect();
    times.sort_by(f64::total_cmp);
    let middle = f64::midpoint(times[REPEATS / 2 - 1], times[REPEATS / 2]);
    [middle, times[0], times[REPEATS - 1]]
}

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [kind, count, dates] = &arguments[..] else {
        panic!("usage: measure <systems|machines> <count> <together|spread>");
    };
    let count: u64 = count.parse().unwrap();
    let spread = match dates.as_str() {
        "together" => false,
        "spread" => true,
        other => panic!("unknown dates: {other}"),
    };
    let period = |index: u64| {
        let shift = if spread { index * (PERIOD / count) } else { 0 };
        SimDuration::from_nanos(PERIOD + shift).unwrap()
    };
    let catalog = Catalog::load([("measure.toml", CONTENT)]).unwrap();
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let horizon = match kind.as_str() {
        "systems" => {
            for index in 0..count {
                engine.register(SystemId(index), period(index)).unwrap();
            }
            // Environ 500 000 échéances, quelle que soit la taille.
            PERIOD * (500_000 / count).max(5)
        }
        "machines" => {
            let part = catalog.resource_id("test:part").unwrap();
            let place = engine.stores_mut().add_inventory().unwrap();
            engine
                .stores_mut()
                .open(place, part, u64::MAX / 2, u64::MAX / 4)
                .unwrap();
            for index in 0..count {
                let recipe = Recipe {
                    inputs: vec![(part, 2)],
                    outputs: vec![(part, 1)],
                    duration: period(index),
                    power: Power::from_watts(1).unwrap(),
                    heat: None,
                };
                engine.add_machine(recipe, place, place);
            }
            engine.run_until(SimTime(PERIOD - 1), |_, _| {}).unwrap();
            // Étalées : 200 fins de cycle. Ensemble : au moins une fin par machine.
            if spread {
                PERIOD + 199 * (PERIOD / count)
            } else {
                PERIOD * (20_000 / count).max(1)
            }
        }
        other => panic!("unknown kind: {other}"),
    };

    let (mut events, mut end) = (0_u64, None);
    let run = time(
        || engine.clone(),
        |engine| {
            events = 0;
            engine.run_until(SimTime(horizon), |_, _| events += 1).unwrap();
            // Chaque essai doit donner exactement le même monde.
            assert_eq!(end.get_or_insert_with(|| engine.clone()).now(), engine.now());
        },
    );
    let end = end.unwrap();
    let mut again = engine.clone();
    again.run_until(SimTime(horizon), |_, _| {}).unwrap();
    assert!(again == end, "two runs differ");

    let lookups = 100_000;
    let look = time(
        || (),
        |()| {
            for index in 0..lookups {
                black_box(end.enabled(SystemId(black_box(index * 7919 % count))));
            }
        },
    );
    let mut text = String::new();
    let saving = time(|| (), |()| text = save(&end, &catalog, "").unwrap());
    let path = std::env::temp_dir().join(format!("simwright-measure-{}.toml", std::process::id()));
    let writing = time(|| (), |()| write_file(&path, &text).unwrap());
    std::fs::remove_file(&path).unwrap();
    let loading = time(|| (), |()| assert!(load(&text, &catalog).unwrap().engine == end));

    let total = events as f64;
    print!("| {kind} | {count} | {dates} | {events} ");
    print!(
        "| {:.0} ({:.0}–{:.0}) ",
        run[0] * 1e3 / total,
        run[1] * 1e3 / total,
        run[2] * 1e3 / total
    );
    if kind == "systems" {
        print!("| {:.0} ", look[0] * 1e3 / lookups as f64);
    } else {
        print!("| – ");
    }
    let milliseconds =
        |[middle, low, high]: [f64; 3]| format!("{:.2} ({:.2}–{:.2})", middle / 1e3, low / 1e3, high / 1e3);
    println!(
        "| {:.0} | {} | {} | {} |",
        text.len() as f64 / 1e3,
        milliseconds(saving),
        milliseconds(writing),
        milliseconds(loading)
    );
}

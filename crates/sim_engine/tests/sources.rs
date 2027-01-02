//! Un quai reçoit des livraisons au hasard : toujours les mêmes pour une même graine.
#![allow(clippy::unwrap_used)]

use sim_engine::{
    Command, Engine, Error, Event, Lot, Random, SimDuration, SimTime, Source, SourceId, SystemId,
};
use sim_industry::Recipe;
use sim_resources::{InventoryId, Line, ResourceId};
use sim_units::Power;

const HOUR: u64 = 3_600_000_000_000;
const ICE: ResourceId = ResourceId(1);
const PART: ResourceId = ResourceId(2);
const FUEL: ResourceId = ResourceId(3);

type Log = Vec<(SimTime, Event)>;

struct Dock {
    engine: Engine,
    place: InventoryId,
}

fn hours(value: u64) -> SimDuration {
    SimDuration::from_nanos(value * HOUR).unwrap()
}

fn dock(capacity: u64) -> Dock {
    let mut engine = Engine::new(hours(1));
    let stores = engine.stores_mut();
    let place = stores.add_inventory().unwrap();
    for resource in [ICE, PART, FUEL] {
        stores.open(place, resource, capacity, 0).unwrap();
    }
    Dock { engine, place }
}

/// Toutes les 20 à 60 h : glace, pièces ou propergol.
fn deliveries(place: InventoryId, name: &str) -> Source {
    let lot = |resource, least, most, weight| Lot {
        resource,
        least,
        most,
        weight,
    };
    Source {
        random: Random::named(2_027, name),
        shortest: hours(20),
        longest: hours(60),
        to: place,
        lots: vec![
            lot(ICE, 5_000, 15_000, 3),
            lot(PART, 100, 500, 2),
            lot(FUEL, 10_000, 10_000, 1),
        ],
    }
}

fn run(engine: &mut Engine, hour: u64) -> Log {
    let mut log = Log::new();
    engine
        .run_until(SimTime(hour * HOUR), |at, event| log.push((at, event)))
        .unwrap();
    log
}

fn from(log: &Log, wanted: SourceId) -> Vec<(SimTime, ResourceId, u64, u64)> {
    let arrivals = log.iter().filter_map(|&(at, event)| match event {
        Event::Arrived {
            source,
            resource,
            delivered,
            lost,
        } if source == wanted => Some((at, resource, delivered, lost)),
        _ => None,
    });
    arrivals.collect()
}

#[test]
fn deliveries_follow_their_description() {
    let mut dock = dock(u64::MAX);
    let source = dock.engine.add_source(deliveries(dock.place, "dock")).unwrap();
    assert_eq!(source.number(), 0);
    let first = dock.engine.source(source).unwrap().next.unwrap();
    let log = run(&mut dock.engine, 240_000);
    let arrivals = from(&log, source);
    assert_eq!(arrivals[0].0, first);
    // 40 h en moyenne : environ 6 000 arrivages.
    assert!(arrivals.len().abs_diff(6_000) < 200, "{}", arrivals.len());
    let mut previous = SimTime(0);
    let mut counts = [0_usize; 3];
    for &(at, resource, delivered, lost) in &arrivals {
        let delay = at.0 - previous.0;
        assert!((20 * HOUR..=60 * HOUR).contains(&delay));
        previous = at;
        let (index, range) = match resource {
            ICE => (0, 5_000..=15_000),
            PART => (1, 100..=500),
            _ => (2, 10_000..=10_000),
        };
        assert!(range.contains(&delivered) && lost == 0);
        counts[index] += 1;
    }
    // Poids 3, 2 et 1.
    for (count, weight) in counts.into_iter().zip([3, 2, 1]) {
        let expected = arrivals.len() * weight / 6;
        assert!(count.abs_diff(expected) < 200, "{counts:?}");
    }
    for (resource, index) in [(ICE, 0), (PART, 1), (FUEL, 2)] {
        let total: u64 = arrivals
            .iter()
            .filter(|arrival| arrival.1 == resource)
            .map(|arrival| arrival.2)
            .sum();
        let balance = dock.engine.stores().balance(dock.place, resource).unwrap();
        assert_eq!(balance.total, total, "{index}");
    }
}

#[test]
fn another_pace_or_another_neighbour_changes_nothing() {
    let mut witness = dock(u64::MAX);
    let source = witness
        .engine
        .add_source(deliveries(witness.place, "dock"))
        .unwrap();
    let log = run(&mut witness.engine, 2_000);
    assert!(log.len() > 30);

    let mut slow = dock(u64::MAX);
    slow.engine.add_source(deliveries(slow.place, "dock")).unwrap();
    let pieces: Log = (0..=2_000).flat_map(|hour| run(&mut slow.engine, hour)).collect();
    assert_eq!(pieces, log);
    assert_eq!(slow.engine, witness.engine);

    // Une autre source, un système et des commandes, ajoutés avant elle.
    let mut busy = dock(u64::MAX);
    let other = busy.engine.add_source(deliveries(busy.place, "moon")).unwrap();
    busy.engine.register(SystemId(1), hours(7)).unwrap();
    let moved = Command::Transfer(Line::new(busy.place, ICE, 1), busy.place);
    busy.engine.submit(SimTime(5 * HOUR), moved).unwrap();
    let same = busy.engine.add_source(deliveries(busy.place, "dock")).unwrap();
    let mixed = run(&mut busy.engine, 2_000);
    assert_eq!(from(&mixed, same), from(&log, source));
    assert_ne!(from(&mixed, other), from(&log, source));
}

#[test]
fn a_stopped_source_keeps_its_calendar() {
    let mut witness = dock(u64::MAX);
    let source = witness
        .engine
        .add_source(deliveries(witness.place, "dock"))
        .unwrap();
    let log = run(&mut witness.engine, 1_000);

    let mut dock = dock(u64::MAX);
    dock.engine.add_source(deliveries(dock.place, "dock")).unwrap();
    for (hour, enabled) in [(300, false), (310, false), (600, true)] {
        let command = Command::SetSource(source, enabled);
        dock.engine.submit(SimTime(hour * HOUR), command).unwrap();
    }
    let partial = run(&mut dock.engine, 1_000);
    let kept: Vec<_> = from(&log, source)
        .into_iter()
        .filter(|arrival| !(300 * HOUR..600 * HOUR).contains(&arrival.0.0))
        .collect();
    assert_eq!(from(&partial, source), kept);
    let changes = partial
        .iter()
        .filter(|(_, event)| matches!(event, Event::SourceChanged(..)));
    assert_eq!(changes.count(), 2);

    dock.engine.set_source(source, false).unwrap();
    assert!(!dock.engine.source(source).unwrap().enabled);
    assert_eq!(run(&mut dock.engine, 2_000), []);
}

#[test]
fn what_does_not_fit_is_lost_and_reported() {
    let mut dock = dock(1_000);
    let place = dock.place;
    let stores = dock.engine.stores_mut();
    stores.set_unit_space(place, FUEL, 3).unwrap();
    stores.limit_space(place, 3_000).unwrap();
    let only = |resource, amount| Source {
        lots: vec![Lot {
            resource,
            least: amount,
            most: amount,
            weight: 1,
        }],
        shortest: hours(10),
        longest: hours(10),
        ..deliveries(place, "dock")
    };
    let ice = dock.engine.add_source(only(ICE, 700)).unwrap();
    let fuel = dock.engine.add_source(only(FUEL, 600)).unwrap();
    let log = run(&mut dock.engine, 20);
    let at = |hour| SimTime(hour * HOUR);
    // La capacité propre de la glace, puis la place commune pour le propergol.
    assert_eq!(from(&log, ice), [(at(10), ICE, 700, 0), (at(20), ICE, 300, 400)]);
    assert_eq!(
        from(&log, fuel),
        [(at(10), FUEL, 600, 0), (at(20), FUEL, 66, 534)]
    );
    assert_eq!(dock.engine.stores().space(place).unwrap().used, 1_000 + 3 * 666);
}

#[test]
fn a_delivery_starts_a_waiting_machine_and_serves_the_commands_of_its_date() {
    let mut dock = dock(u64::MAX);
    let place = dock.place;
    let source = Source {
        shortest: hours(10),
        longest: hours(10),
        lots: vec![Lot {
            resource: PART,
            least: 5,
            most: 5,
            weight: 1,
        }],
        ..deliveries(place, "dock")
    };
    dock.engine.add_source(source).unwrap();
    let stores = dock.engine.stores_mut();
    let hold = stores.add_inventory().unwrap();
    stores.open(hold, PART, 10, 0).unwrap();
    let recipe = Recipe {
        inputs: vec![(PART, 1)],
        outputs: Vec::new(),
        duration: hours(1),
        power: Power::default(),
        heat: None,
    };
    let machine = dock.engine.add_machine(recipe, place, place);
    let load = Command::Transfer(Line::new(place, PART, 4), hold);
    let load = dock.engine.submit(SimTime(10 * HOUR), load).unwrap();
    let log = run(&mut dock.engine, 10);
    assert!(matches!(
        log[1..],
        [
            (_, Event::Arrived { delivered: 5, .. }),
            (_, Event::Transferred(done)),
            (_, Event::Started(started))
        ] if done == load && started == machine
    ));
}

#[test]
fn a_wrong_description_is_refused() {
    let mut dock = dock(10);
    let good = deliveries(dock.place, "dock");
    let mut late = good.clone();
    late.longest = hours(19);
    let mut reversed = good.clone();
    reversed.lots[0].most = 1;
    let mut weightless = good.clone();
    for lot in &mut weightless.lots {
        lot.weight = 0;
    }
    let mut empty = good.clone();
    empty.lots.clear();
    for source in [late, reversed, weightless, empty] {
        assert_eq!(dock.engine.add_source(source), Err(Error::InvalidSource));
    }
    let mut elsewhere = good.clone();
    elsewhere.lots[1].resource = ResourceId(9);
    assert_eq!(dock.engine.add_source(elsewhere), Err(Error::UnknownStock));

    let stranger = dock.engine.clone().add_source(good).unwrap();
    assert_eq!(dock.engine.source(stranger), None);
    assert_eq!(dock.engine.set_source(stranger, true), Err(Error::UnknownSource));
    assert_eq!(
        dock.engine.submit(SimTime(1), Command::SetSource(stranger, true)),
        Err(Error::UnknownSource)
    );
}

#[test]
fn deliveries_end_with_the_horizon() {
    let mut dock = dock(u64::MAX);
    let source = dock.engine.add_source(deliveries(dock.place, "dock")).unwrap();
    dock.engine.pause();
    let mut late = Source {
        shortest: SimDuration::from_nanos(u64::MAX).unwrap(),
        longest: SimDuration::from_nanos(u64::MAX).unwrap(),
        ..deliveries(dock.place, "late")
    };
    late.lots.truncate(1);
    let last = dock.engine.add_source(late).unwrap();
    dock.engine.set_source(source, false).unwrap();
    dock.engine.resume();
    assert_eq!(run_all(&mut dock.engine), 1);
    assert_eq!(dock.engine.source(last).unwrap().next, None);
    assert_eq!(dock.engine.source(source).unwrap().next, None);
}

fn run_all(engine: &mut Engine) -> usize {
    let mut count = 0;
    engine.run_until(SimTime(u64::MAX), |_, _| count += 1).unwrap();
    count
}

//! Seuils surveillés, jauges, et capacités qui changent en cours de partie.
#![allow(clippy::unwrap_used)]

use sim_engine::{Alarm, AlarmId, Command, Engine, Error, Event, Random, SimDuration, SimTime};
use sim_industry::{Battery, BatteryId, Blocked, MachineId, Recipe, Status};
use sim_resources::{InventoryId, Line, Refusal, ResourceId};
use sim_units::{Energy, Power};

const SECOND: u64 = 1_000_000_000;
const AIR: ResourceId = ResourceId(1);
const WASTE: ResourceId = ResourceId(2);

type Log = Vec<(SimTime, Event)>;

fn seconds(value: u64) -> SimTime {
    SimTime(value * SECOND)
}

fn watts(value: u64) -> Power {
    Power::from_watts(value).unwrap()
}

fn joules(value: u64) -> Energy {
    Energy::from_joules(value)
}

fn recipe(inputs: &[(ResourceId, u64)], outputs: &[(ResourceId, u64)], duration: u64, power: u64) -> Recipe {
    Recipe {
        inputs: inputs.to_vec(),
        outputs: outputs.to_vec(),
        duration: SimDuration::from_secs(duration).unwrap(),
        power: watts(power),
        heat: None,
    }
}

fn run(engine: &mut Engine, until: u64) -> Log {
    let mut log = Log::new();
    engine
        .run_until(seconds(until), |at, event| log.push((at, event)))
        .unwrap();
    log
}

fn levels(log: &Log) -> Vec<(u64, AlarmId, bool)> {
    log.iter()
        .filter_map(|(at, event)| match event {
            Event::LevelLow(id, low) => Some((at.0, *id, *low)),
            _ => None,
        })
        .collect()
}

/// Un réservoir de 100 d'air et un équipage qui en prend 10 par minute.
fn ship() -> (Engine, InventoryId, MachineId) {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let stores = engine.stores_mut();
    let tank = stores.add_inventory().unwrap();
    stores.open(tank, AIR, 100, 50).unwrap();
    stores.open(tank, WASTE, 1_000, 0).unwrap();
    let crew = engine.add_machine(recipe(&[(AIR, 10)], &[(WASTE, 10)], 60, 0), tank, tank);
    (engine, tank, crew)
}

fn battery(engine: &mut Engine, capacity: u64, charge: u64, recharge: u64) -> BatteryId {
    engine.add_battery(Battery {
        capacity: joules(capacity),
        charge: joules(charge),
        recharge: watts(recharge),
    })
}

#[test]
fn a_stock_signals_each_crossing_once() {
    let (mut engine, tank, crew) = ship();
    let air = |below| Alarm::Stock {
        place: tank,
        resource: AIR,
        below,
    };
    let alarm = engine.add_alarm(air(20)).unwrap();
    let low = engine.add_alarm(air(60)).unwrap();
    let never = engine.add_alarm(air(0)).unwrap();
    // Déjà bas : pas d'événement, mais l'état se lit.
    assert!(engine.alarm(low).unwrap().low);
    assert!(!engine.alarm(alarm).unwrap().low);

    let stores = engine.stores_mut();
    let bottle = stores.add_inventory().unwrap();
    stores.open(bottle, AIR, 100, 30).unwrap();
    let refill = Command::Transfer(Line::new(bottle, AIR, 30), tank);
    engine.submit(seconds(250), refill).unwrap();
    let log = run(&mut engine, 600);
    // 50, 40, 30, puis exactement 20 à 180 s, et 10 à 240 s.
    assert_eq!(
        levels(&log),
        [
            (240 * SECOND, alarm, true),
            (250 * SECOND, alarm, false),
            (420 * SECOND, alarm, true)
        ]
    );
    // Dernier signal de sa date.
    let at_240: Vec<_> = log.iter().filter(|(at, _)| *at == seconds(240)).collect();
    assert_eq!(at_240[0].1, Event::Finished(crew));
    assert_eq!(at_240[1].1, Event::Started(crew));
    assert_eq!(at_240[2].1, Event::LevelLow(alarm, true));
    assert!(!engine.alarm(never).unwrap().low);
}

#[test]
fn an_alarm_can_be_replaced() {
    let (mut engine, tank, _) = ship();
    let air = |below| Alarm::Stock {
        place: tank,
        resource: AIR,
        below,
    };
    let alarm = engine.add_alarm(air(5)).unwrap();
    let change = Command::SetAlarm(alarm, air(45));
    engine.submit(seconds(10), change.clone()).unwrap();
    engine.submit(seconds(70), change.clone()).unwrap();
    assert_eq!(levels(&run(&mut engine, 30)), []);
    assert_eq!(engine.alarm(alarm).unwrap().alarm, air(45));
    let log = run(&mut engine, 80);
    assert_eq!(levels(&log), [(60 * SECOND, alarm, true)]);
    assert!(!log.contains(&(seconds(70), Event::AlarmChanged(alarm)))); // rien de nouveau
    // Entre deux avances, l'écart est signalé à l'avance suivante.
    engine.set_alarm(alarm, air(40)).unwrap();
    assert!(engine.alarm(alarm).unwrap().low);
    assert_eq!(levels(&run(&mut engine, 81)), [(80 * SECOND, alarm, false)]);

    let battery = battery(&mut engine, 10, 10, 0);
    let other = Engine::new(SimDuration::from_secs(1).unwrap());
    let level = Alarm::Battery {
        battery,
        below: joules(5),
    };
    assert_eq!(other.clone().add_alarm(level), Err(Error::UnknownBattery));
    assert_eq!(other.clone().add_alarm(air(1)), Err(Error::UnknownStock));
    assert_eq!(other.clone().set_alarm(alarm, air(1)), Err(Error::UnknownAlarm));
    assert_eq!(other.clone().submit(seconds(1), change), Err(Error::UnknownAlarm));
}

#[test]
fn a_battery_crosses_its_threshold_at_the_exact_nanosecond() {
    let (mut engine, tank, _) = ship();
    let cell = battery(&mut engine, 1_000, 1_000, 0);
    let pump = engine.add_machine(recipe(&[], &[(WASTE, 1)], 100, 7), tank, tank);
    engine.set_battery(pump, Some(cell)).unwrap();
    engine.set_cycles(pump, Some(1)).unwrap();
    let below = joules(500);
    let alarm = engine.add_alarm(Alarm::Battery { battery: cell, below }).unwrap();
    engine
        .submit(seconds(110), Command::SetRecharge(cell, watts(3)))
        .unwrap();
    let log = levels(&run(&mut engine, 300));
    // 500 J à 7 W, puis 300 J à 110 s et 200 J à 3 W.
    let (down, up) = (500 * SECOND / 7 + 1, 110 * SECOND + (200 * SECOND).div_ceil(3));
    assert_eq!(log, [(down, alarm, true), (up, alarm, false)]);
}

#[test]
fn a_level_above_the_capacity_is_never_reached() {
    let (mut engine, _, _) = ship();
    let cell = battery(&mut engine, 100, 10, 5);
    for below in [0, 101] {
        let below = joules(below);
        engine.add_alarm(Alarm::Battery { battery: cell, below }).unwrap();
    }
    let full = engine
        .add_alarm(Alarm::Battery {
            battery: cell,
            below: joules(100),
        })
        .unwrap();
    assert_eq!(levels(&run(&mut engine, 60)), [(18 * SECOND, full, false)]);
}

/// Batteries, machines et recharges partagées tirées au hasard : chaque passage est
/// signalé une fois, à la première nanoseconde où il est vrai, quel que soit le découpage.
#[test]
fn alarms_do_not_depend_on_the_way_time_advances() {
    for seed in 0..40 {
        let mut random = Random::named(seed, "alarms");
        let mut draw = |least, most| random.between(least, most);
        let (mut engine, tank, _) = ship();
        engine.set_power_limit(Some(watts(draw(5, 40))));
        let mut watched = Vec::new();
        for _ in 0..3 {
            let capacity = draw(200, 2_000);
            let cell = battery(&mut engine, capacity, draw(0, 2_000), draw(0, 15));
            if draw(0, 1) == 1 {
                engine
                    .set_recharge_priority(cell, Some(draw(0, 3) as u32))
                    .unwrap();
            }
            let machine =
                engine.add_machine(recipe(&[], &[(WASTE, 1)], draw(3, 50), draw(1, 20)), tank, tank);
            engine.set_battery(machine, Some(cell)).unwrap();
            let below = joules(draw(1, capacity));
            let alarm = Alarm::Battery { battery: cell, below };
            watched.push((engine.add_alarm(alarm).unwrap(), cell, below));
            let at = seconds(draw(1, 300));
            engine
                .submit(at, Command::SetBatteryCapacity(cell, joules(draw(100, 2_000))))
                .unwrap();
            engine
                .submit(at, Command::SetRecharge(cell, watts(draw(0, 15))))
                .unwrap();
        }
        let start = engine.clone();
        let whole = run(&mut engine, 400);
        let mut cut = start.clone();
        let mut parts = Log::new();
        while cut.now() < seconds(400) {
            let step = draw(1, 7 * SECOND);
            let target = SimTime((cut.now().0 + step).min(400 * SECOND));
            cut.run_until(target, |at, event| parts.push((at, event)))
                .unwrap();
            for &(alarm, cell, below) in &watched {
                let low = cut.battery(cell).unwrap().charge < below;
                assert_eq!(cut.alarm(alarm).unwrap().low, low, "seed {seed}");
            }
        }
        assert_eq!(parts, whole, "seed {seed}");
        assert_eq!(cut, engine, "seed {seed}");
        // Une nanoseconde avant, le niveau n'avait pas encore passé le seuil.
        for (at, id, low) in levels(&whole) {
            let mut before = start.clone();
            before.run_until(SimTime(at - 1), |_, _| {}).unwrap();
            assert_eq!(before.alarm(id).unwrap().low, !low, "seed {seed}");
        }
    }
}

#[test]
fn a_tank_can_grow_shrink_and_close() {
    let (mut engine, tank, crew) = ship();
    let capacity = |capacity| Command::SetCapacity {
        place: tank,
        resource: AIR,
        capacity,
    };
    engine.submit(seconds(1), capacity(49)).unwrap();
    engine.submit(seconds(2), capacity(50)).unwrap();
    engine.submit(seconds(3), capacity(200)).unwrap();
    let log = run(&mut engine, 3);
    assert!(matches!(
        log[1],
        (_, Event::Refused(_, Refusal::NotEnoughRoom { room: 49, .. }))
    ));
    let changed = Event::CapacityChanged {
        place: tank,
        resource: AIR,
        capacity: 200,
    };
    assert_eq!(log.last(), Some(&(seconds(3), changed)));
    assert_eq!(engine.stores().balance(tank, AIR).unwrap().room(), 150);

    let space = |capacity| Command::LimitSpace {
        place: tank,
        capacity,
    };
    // 50 d'air, et la place promise à 10 de rejets.
    engine.submit(seconds(4), space(59)).unwrap();
    engine.submit(seconds(5), space(60)).unwrap();
    let log = run(&mut engine, 5);
    assert!(matches!(
        log[0].1,
        Event::Refused(_, Refusal::NotEnoughSpace { .. })
    ));
    assert_eq!(log[1].1, Event::SpaceChanged(tank, 60));

    // Vide, le réservoir se ferme avec une capacité nulle.
    engine.submit(seconds(6), space(1_000)).unwrap();
    engine.submit(seconds(400), capacity(0)).unwrap();
    run(&mut engine, 400);
    assert_eq!(engine.stores().room_for(tank, AIR), Some(0));
    assert!(matches!(engine.machine(crew), Some(Status::Blocked(_))));
    let unknown = engine.stores_mut().set_capacity(tank, ResourceId(9), 1);
    assert_eq!(unknown, Err(Refusal::NotStored(tank, ResourceId(9))));
}

#[test]
fn a_larger_tank_wakes_the_machine_that_waits_for_room() {
    let (mut engine, tank, _) = ship();
    let plant = engine.add_machine(recipe(&[], &[(AIR, 60)], 10, 0), tank, tank);
    engine
        .submit(
            seconds(7),
            Command::SetCapacity {
                place: tank,
                resource: AIR,
                capacity: 500,
            },
        )
        .unwrap();
    assert!(run(&mut engine, 7).contains(&(seconds(7), Event::Started(plant))));
}

#[test]
fn a_battery_keeps_the_energy_of_its_cycles_when_it_shrinks() {
    let (mut engine, tank, _) = ship();
    let cell = battery(&mut engine, 1_000, 1_000, 0);
    let pump = engine.add_machine(recipe(&[], &[(WASTE, 1)], 10, 50), tank, tank);
    engine.set_battery(pump, Some(cell)).unwrap();
    engine
        .submit(seconds(4), Command::SetBatteryCapacity(cell, joules(100)))
        .unwrap();
    let log = run(&mut engine, 4);
    // Il reste 6 s à 50 W à fournir : la capacité ne descend pas plus bas.
    assert_eq!(
        log.last().unwrap().1,
        Event::BatteryCapacityChanged(cell, joules(300))
    );
    let state = engine.battery(cell).unwrap();
    assert_eq!((state.charge, state.reserved), (joules(300), joules(300)));
    let log = run(&mut engine, 10);
    assert!(log.contains(&(seconds(10), Event::Finished(pump))));
    assert_eq!(engine.battery(cell).unwrap().charge, Energy::default());

    // Plus grande, elle ne gagne que de la place.
    engine.set_battery_capacity(cell, joules(2_000)).unwrap();
    let state = engine.battery(cell).unwrap();
    assert_eq!((state.capacity, state.charge), (joules(2_000), joules(0)));
    let same = Command::SetBatteryCapacity(cell, joules(2_000));
    engine.submit(seconds(11), same.clone()).unwrap();
    assert_eq!(run(&mut engine, 11), []);
    let mut other = Engine::new(SimDuration::from_secs(1).unwrap());
    assert_eq!(
        other.set_battery_capacity(cell, joules(1)),
        Err(Error::UnknownBattery)
    );
    assert_eq!(other.submit(seconds(1), same), Err(Error::UnknownBattery));
}

#[test]
fn a_machine_changes_its_source_at_a_date() {
    let (mut engine, tank, _) = ship();
    let cell = battery(&mut engine, 1_000, 1_000, 0);
    let pump = engine.add_machine(recipe(&[], &[(WASTE, 1)], 10, 20), tank, tank);
    let source = |battery| Command::SetBattery {
        machine: pump,
        battery,
    };
    engine.submit(seconds(5), source(Some(cell))).unwrap();
    engine.submit(seconds(15), source(None)).unwrap();
    let log = run(&mut engine, 25);
    assert!(log.contains(&(seconds(5), Event::BatteryChanged(pump, Some(cell)))));
    assert!(log.contains(&(seconds(15), Event::BatteryChanged(pump, None))));
    // Seul le cycle de 10 à 20 s vient de la batterie.
    assert_eq!(engine.battery(cell).unwrap().charge, joules(800));
    assert_eq!(engine.energy_used(), joules(300));
    let other = Engine::new(SimDuration::from_secs(1).unwrap());
    let refused = |command| other.clone().submit(seconds(1), command);
    assert_eq!(refused(source(None)), Err(Error::UnknownMachine));
    let mut small = other.clone();
    let place = small.stores_mut().add_inventory().unwrap();
    for _ in 0..2 {
        small.add_machine(recipe(&[], &[], 1, 0), place, place);
    }
    assert_eq!(
        small.submit(seconds(1), source(Some(cell))),
        Err(Error::UnknownBattery)
    );
}

#[test]
fn a_gauge_reads_the_flows_of_the_cycles_in_progress() {
    let (mut engine, tank, crew) = ship();
    let recycler = engine.add_machine(recipe(&[(WASTE, 5)], &[(AIR, 4)], 30, 500), tank, tank);
    engine.set_power_limit(Some(watts(100)));
    run(&mut engine, 1);
    let gauge = engine.stock_gauge(tank, AIR).unwrap();
    assert_eq!((gauge.entering, gauge.leaving), (0, 166_666_666));
    // 50 unités à 10 par minute : 300 s, à l'arrondi du débit près.
    let left = gauge.time_to_empty().unwrap().nanos();
    assert!((300 * SECOND..301 * SECOND).contains(&left), "{left}");
    assert_eq!(gauge.time_to_full(), None);

    // Avec du courant et des rejets, le recycleur rend 8 par minute.
    engine.set_power_limit(None);
    run(&mut engine, 61);
    assert!(matches!(engine.machine(recycler), Some(Status::Running { .. })));
    let gauge = engine.stock_gauge(tank, AIR).unwrap();
    assert_eq!((gauge.entering, gauge.leaving), (133_333_333, 166_666_666));
    assert_eq!(gauge.balance.total, 40);

    // Sans équipage, le réservoir monte : 60 de place, dont 4 promis.
    engine
        .submit(seconds(62), Command::SetMachine(crew, false))
        .unwrap();
    run(&mut engine, 121);
    let gauge = engine.stock_gauge(tank, AIR).unwrap();
    assert_eq!(gauge.leaving, 0);
    assert!(gauge.time_to_full().is_some() == (gauge.entering > 0));
    assert_eq!(gauge.time_to_empty(), None);
    assert!(engine.stock_gauge(tank, ResourceId(9)).is_none());
}

#[test]
fn a_battery_tells_the_time_that_is_left() {
    let (mut engine, tank, _) = ship();
    let cell = battery(&mut engine, 1_000, 600, 5);
    let pump = engine.add_machine(recipe(&[], &[(WASTE, 1)], 10, 20), tank, tank);
    engine.set_battery(pump, Some(cell)).unwrap();
    let state = engine.battery(cell).unwrap();
    assert_eq!(state.time_to_full(), SimDuration::from_secs(80));
    run(&mut engine, 4);
    let state = engine.battery(cell).unwrap();
    assert_eq!((state.drawn, state.received), (watts(20), watts(5)));
    assert_eq!(state.charge, joules(540));
    assert_eq!(state.time_to_empty(), SimDuration::from_secs(36));
    assert_eq!(state.time_to_full(), None);
    // À l'arrêt et pleine, plus rien ne bouge.
    engine
        .submit(seconds(5), Command::SetMachine(pump, false))
        .unwrap();
    run(&mut engine, 1_000);
    let state = engine.battery(cell).unwrap();
    assert_eq!((state.time_to_full(), state.time_to_empty()), (None, None));
    assert!(!matches!(
        engine.machine(pump),
        Some(Status::Blocked(Blocked::Battery { .. }))
    ));
}

//! Un robot minier travaille sur sa batterie, puis se recharge.
#![allow(clippy::unwrap_used)]

use sim_engine::{Command, Engine, Error, Event, SimDuration, SimTime};
use sim_industry::{Battery, BatteryId, Blocked, MachineId, Recipe, Status};
use sim_resources::{InventoryId, ResourceId};
use sim_units::{Energy, Power};

const SECOND: u64 = 1_000_000_000;
const ORE: ResourceId = ResourceId(1);

fn watts(value: u64) -> Power {
    Power::from_watts(value).unwrap()
}

fn joules(value: u64) -> Energy {
    Energy::from_joules(value)
}

/// Une unité de minerai par cycle : 100 W pendant 10 s, soit 1 000 J.
fn dig() -> Recipe {
    Recipe {
        inputs: Vec::new(),
        outputs: vec![(ORE, 1)],
        duration: SimDuration::from_secs(10).unwrap(),
        power: watts(100),
        heat: None,
    }
}

struct Mine {
    engine: Engine,
    place: InventoryId,
    battery: BatteryId,
    robot: MachineId,
}

fn mine(capacity: u64, charge: u64, recharge: u64) -> Mine {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let place = engine.stores_mut().add_inventory().unwrap();
    engine.stores_mut().open(place, ORE, u64::MAX, 0).unwrap();
    let battery = engine.add_battery(Battery {
        capacity: joules(capacity),
        charge: joules(charge),
        recharge: watts(recharge),
    });
    let robot = engine.add_machine(dig(), place, place);
    engine.set_battery(robot, Some(battery)).unwrap();
    Mine {
        engine,
        place,
        battery,
        robot,
    }
}

impl Mine {
    fn run(&mut self, seconds: u64) -> Vec<(u64, Event)> {
        let mut log = Vec::new();
        self.engine
            .run_until(SimTime(seconds * SECOND), |at, event| {
                assert_eq!(at.0 % SECOND, 0);
                log.push((at.0 / SECOND, event));
            })
            .unwrap();
        log
    }

    /// Charge et part promise, en joules.
    fn charge(&self) -> (u128, u128) {
        let state = self.engine.battery(self.battery).unwrap();
        (state.charge.joules().0, state.reserved.joules().0)
    }
}

#[test]
fn a_robot_works_until_its_battery_is_too_low() {
    let mut mine = mine(2_500, 2_500, 0);
    let robot = mine.robot;
    mine.run(4);
    assert_eq!(mine.charge(), (2_100, 600));
    let log = mine.run(60);
    let blocked = Blocked::Battery {
        needed: joules(1_000),
        free: joules(500),
    };
    assert_eq!(
        log,
        [
            (10, Event::Finished(robot)),
            (10, Event::Started(robot)),
            (20, Event::Finished(robot)),
            (20, Event::Blocked(robot, blocked)),
        ]
    );
    assert_eq!(mine.engine.machine(robot), Some(Status::Blocked(blocked)));
    assert_eq!(mine.charge(), (500, 0));
    // Rien n'a été pris à l'alimentation commune.
    assert_eq!(mine.engine.energy_used(), Energy::default());
}

#[test]
fn a_docked_battery_wakes_the_robot_at_the_exact_date() {
    let mut mine = mine(2_000, 0, 0);
    let (robot, battery) = (mine.robot, mine.battery);
    let plug = |second, power| {
        (
            SimTime(second * SECOND),
            Command::SetRecharge(battery, watts(power)),
        )
    };
    for (at, command) in [plug(5, 50), plug(6, 50), plug(35, 0)] {
        mine.engine.submit(at, command).unwrap();
    }
    assert_eq!(mine.run(24).len(), 2); // bloqué, puis branché une seule fois
    assert_eq!(mine.charge(), (950, 0));
    // 1 000 J à 50 W : 20 s après le branchement. Le cycle prend 100 W, la prise en rend 50.
    assert_eq!(mine.run(25), [(25, Event::Started(robot))]);
    let log = mine.run(300);
    assert_eq!(log[0], (35, Event::Finished(robot)));
    assert_eq!(log[1], (35, Event::RechargeChanged(battery, Power::default())));
    assert!(matches!(log[2], (35, Event::Blocked(_, Blocked::Battery { .. }))));
    assert_eq!((log.len(), mine.charge()), (3, (500, 0)));
}

#[test]
fn a_full_battery_takes_no_more() {
    let mut mine = mine(3_000, 9_999, 1_000);
    assert_eq!(mine.charge(), (3_000, 0));
    mine.run(5);
    assert_eq!(mine.charge(), (3_000, 500));
    mine.engine.set_recharge(mine.battery, watts(40)).unwrap();
    mine.run(10);
    assert_eq!(mine.charge(), (2_700, 1_000));
}

#[test]
fn a_cycle_larger_than_the_battery_never_starts() {
    let mut mine = mine(999, 999, 1_000);
    let log = mine.run(1_000);
    assert!(
        matches!(log[..], [(0, Event::Blocked(_, Blocked::Battery { .. }))]),
        "{log:?}"
    );
}

#[test]
fn a_battery_replaces_the_common_supply() {
    let mut mine = mine(1_000, 1_000, 0);
    mine.engine.set_power_limit(Some(Power::default()));
    mine.engine.set_energy_budget(Some(Energy::default()));
    let wired = mine.engine.add_machine(dig(), mine.place, mine.place);
    mine.run(5);
    assert!(matches!(
        mine.engine.machine(mine.robot),
        Some(Status::Running { .. })
    ));
    assert!(matches!(
        mine.engine.machine(wired),
        Some(Status::Blocked(Blocked::Power { .. }))
    ));
    assert_eq!(mine.engine.power_used(), Power::default());
    // Un changement de source attend la fin du cycle.
    mine.engine.set_power_limit(None);
    mine.engine.set_energy_budget(None);
    mine.engine.set_cycles(wired, Some(0)).unwrap();
    mine.engine.set_battery(mine.robot, None).unwrap();
    mine.run(9);
    assert_eq!(
        (mine.charge(), mine.engine.power_used()),
        ((100, 100), Power::default())
    );
    mine.run(12);
    assert_eq!((mine.charge(), mine.engine.power_used()), ((0, 0), watts(100)));
    assert_eq!(mine.engine.energy_used(), joules(200));
}

#[test]
fn unknown_batteries_are_refused() {
    let mut other = mine(1, 1, 0);
    let stranger = other.engine.add_battery(Battery {
        capacity: joules(1),
        charge: joules(1),
        recharge: watts(1),
    });
    assert_eq!(stranger.number(), 1);
    let mut mine = mine(1, 1, 0);
    let command = Command::SetRecharge(stranger, watts(1));
    assert_eq!(
        mine.engine.submit(SimTime(1), command),
        Err(Error::UnknownBattery)
    );
    assert_eq!(
        mine.engine.set_recharge(stranger, watts(1)),
        Err(Error::UnknownBattery)
    );
    assert_eq!(
        mine.engine.set_battery(mine.robot, Some(stranger)),
        Err(Error::UnknownBattery)
    );
    assert_eq!(mine.engine.battery(stranger), None);
    let robot = other.engine.add_machine(dig(), other.place, other.place);
    assert_eq!(mine.engine.set_battery(robot, None), Err(Error::UnknownMachine));
}

/// Modèle naïf : il avance d'une nanoseconde à la fois. À cette échelle, un
/// milliwatt pendant une nanoseconde vaut un picojoule.
#[derive(Clone, Copy)]
struct Plain {
    power: u64,
    duration: u64,
    battery: usize,
    until: Option<u64>,
}

#[test]
fn dates_and_charges_match_a_step_by_step_model() {
    let picojoules = |value: u64| {
        SimDuration::from_nanos(value)
            .map_or_else(Energy::default, |time| Power::from_milliwatts(1).during(time))
    };
    let mut starts = 0;
    for seed in 0..200_u64 {
        let mut state = seed;
        let mut draw = |bound: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % bound
        };
        let mut engine = Engine::new(SimDuration::from_nanos(1).unwrap());
        let place = engine.stores_mut().add_inventory().unwrap();
        engine.stores_mut().open(place, ORE, u64::MAX, 0).unwrap();
        // Capacité, charge et recharge.
        let mut batteries = [(); 2].map(|()| (40 + draw(200), draw(40), draw(6)));
        let ids = batteries.map(|(capacity, charge, recharge)| {
            engine.add_battery(Battery {
                capacity: picojoules(capacity),
                charge: picojoules(charge),
                recharge: Power::from_milliwatts(recharge),
            })
        });
        let mut machines = [(); 4].map(|()| Plain {
            power: draw(8),
            duration: 1 + draw(12),
            battery: draw(2) as usize,
            until: None,
        });
        let robots = machines.map(|plain| {
            let robot = engine.add_machine(
                Recipe {
                    duration: SimDuration::from_nanos(plain.duration).unwrap(),
                    power: Power::from_milliwatts(plain.power),
                    ..dig()
                },
                place,
                place,
            );
            engine.set_battery(robot, Some(ids[plain.battery])).unwrap();
            robot
        });
        let mut plug = None;
        for now in 0..400 {
            let (mut expected, mut found) = (Vec::new(), Vec::new());
            for (index, machine) in machines.iter_mut().enumerate() {
                if machine.until == Some(now) {
                    machine.until = None;
                    expected.push(Event::Finished(robots[index]));
                }
            }
            if let Some((battery, power)) = plug.take() {
                let (_, _, recharge): &mut (u64, u64, u64) = &mut batteries[battery];
                if std::mem::replace(recharge, power) != power {
                    expected.push(Event::RechargeChanged(
                        ids[battery],
                        Power::from_milliwatts(power),
                    ));
                }
            }
            let promised = |machines: &[Plain], battery| -> u64 {
                let busy = machines.iter().filter(|machine| machine.battery == battery);
                busy.filter_map(|machine| Some(machine.power * (machine.until? - now)))
                    .sum()
            };
            for index in 0..machines.len() {
                let machine = machines[index];
                let free = batteries[machine.battery].1 - promised(&machines, machine.battery);
                if machine.until.is_none() && machine.power * machine.duration <= free {
                    machines[index].until = Some(now + machine.duration);
                    expected.push(Event::Started(robots[index]));
                    starts += 1;
                }
            }
            engine
                .run_until(SimTime(now), |_, event| {
                    if !matches!(event, Event::Blocked(..)) {
                        found.push(event);
                    }
                })
                .unwrap();
            assert_eq!(found, expected, "seed {seed}, {now} ns");
            for (battery, (capacity, charge, recharge)) in batteries.iter_mut().enumerate() {
                let state = engine.battery(ids[battery]).unwrap();
                assert_eq!(state.charge, picojoules(*charge), "seed {seed}, {now} ns");
                assert_eq!(state.reserved, picojoules(promised(&machines, battery)));
                let busy = machines
                    .iter()
                    .filter(|machine| machine.battery == battery && machine.until.is_some());
                let drawn: u64 = busy.map(|machine| machine.power).sum();
                *charge = (*charge + *recharge - drawn).min(*capacity);
            }
            if draw(15) == 0 {
                let (battery, power) = (draw(2) as usize, draw(8));
                let command = Command::SetRecharge(ids[battery], Power::from_milliwatts(power));
                engine.submit(SimTime(now + 1), command).unwrap();
                plug = Some((battery, power));
            }
        }
    }
    assert!(starts > 10_000, "{starts}");
}

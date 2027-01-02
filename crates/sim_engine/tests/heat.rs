//! Une foreuse et un support de vie partagent des radiateurs.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroU64;

use sim_engine::{Command, Engine, Error, Event, Random, SimDuration, SimTime};
use sim_industry::{
    Blocked, Circuit, CircuitId, CoolingStep, HeatLink, MachineId, Maintenance, Recipe, Status,
};
use sim_resources::{InventoryId, ResourceId};
use sim_units::{Energy, Power};

const SECOND: u64 = 1_000_000_000;

fn watts(value: u64) -> Power {
    Power::from_watts(value).unwrap()
}

fn joules(value: u64) -> Energy {
    Energy::from_joules(value)
}

fn steps(values: &[(u64, u64)]) -> Vec<CoolingStep> {
    let step = |&(from, power)| CoolingStep {
        from: joules(from),
        power: watts(power),
    };
    values.iter().map(step).collect()
}

fn circuit(load: u64, cooling: &[(u64, u64)], alert: Option<u64>) -> Circuit {
    Circuit {
        heat: Energy::default(),
        load: watts(load),
        cooling: steps(cooling),
        alert: alert.map(joules),
    }
}

/// Un cycle de 10 s, qui produit une unité.
fn cycle(power: u64) -> Recipe {
    Recipe {
        inputs: Vec::new(),
        outputs: vec![(ResourceId(1), 1)],
        duration: SimDuration::from_secs(10).unwrap(),
        power: watts(power),
        heat: None,
    }
}

struct Ship {
    engine: Engine,
    hold: InventoryId,
    circuit: CircuitId,
}

fn ship(circuit: Circuit) -> Ship {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let hold = engine.stores_mut().add_inventory().unwrap();
    engine
        .stores_mut()
        .open(hold, ResourceId(1), u64::MAX, 0)
        .unwrap();
    let circuit = engine.add_circuit(circuit).unwrap();
    Ship {
        engine,
        hold,
        circuit,
    }
}

impl Ship {
    fn machine(&mut self, recipe: Recipe, limit: Option<u64>) -> MachineId {
        let id = self.engine.add_machine(recipe, self.hold, self.hold);
        let link = HeatLink {
            circuit: self.circuit,
            limit: limit.map(joules),
        };
        self.engine.set_circuit(id, Some(link)).unwrap();
        id
    }

    /// Dates en millisecondes entières, arrondies vers le bas.
    fn run(&mut self, seconds: u64) -> Vec<(u64, Event)> {
        let mut log = Vec::new();
        self.engine
            .run_until(SimTime(seconds * SECOND), |at, event| {
                log.push((at.0 / 1_000_000, event));
            })
            .unwrap();
        log
    }

    fn heat(&self) -> Energy {
        self.engine.circuit(self.circuit).unwrap().heat
    }

    fn submit(&mut self, second: u64, command: Command) {
        self.engine.submit(SimTime(second * SECOND), command).unwrap();
    }
}

#[test]
fn an_excess_of_two_megawatts_for_a_minute_adds_120_megajoules() {
    let mut ship = ship(circuit(3_000_000, &[(0, 1_000_000)], None));
    ship.run(60);
    assert_eq!(ship.heat(), joules(120_000_000));
    let evacuated = |ship: &Ship| ship.engine.circuit(ship.circuit).unwrap().evacuated;
    assert_eq!(evacuated(&ship), watts(1_000_000));
    // Une aile sur deux : moitié moins de puissance évacuée.
    ship.engine
        .set_cooling(ship.circuit, steps(&[(0, 500_000)]))
        .unwrap();
    assert_eq!(evacuated(&ship), watts(500_000));
    assert_eq!(ship.heat(), joules(120_000_000));
    ship.run(61);
    assert_eq!(ship.heat(), joules(122_500_000));
}

/// La foreuse finit son cycle, puis attend. Le support de vie continue.
#[test]
fn losing_a_wing_during_a_cycle_stops_the_drill_first() {
    let mut ship = ship(circuit(0, &[(0, 1_000)], Some(6_000)));
    let drill = ship.machine(cycle(1_500), Some(5_000));
    // Consomme, mais ne chauffe pas ce circuit.
    let cold = Recipe {
        heat: Some(Power::default()),
        ..cycle(200)
    };
    let life = ship.machine(cold, None);
    let id = ship.circuit;
    ship.submit(
        5,
        Command::SetCooling {
            circuit: id,
            cooling: steps(&[(0, 500)]),
        },
    );
    ship.submit(
        5,
        Command::SetCooling {
            circuit: id,
            cooling: steps(&[(0, 500)]),
        },
    );
    let log = ship.run(15);
    let blocked = Blocked::Heat {
        heat: joules(7_500),
        limit: joules(5_000),
    };
    // 2 500 J à 5 s, puis 1 000 W d'excédent ; ensuite 500 W évacués.
    assert_eq!(
        log,
        [
            (0, Event::Started(drill)),
            (0, Event::Started(life)),
            (5_000, Event::CoolingChanged(id)),
            (8_500, Event::Overheated(id)),
            (10_000, Event::Finished(drill)),
            (10_000, Event::Finished(life)),
            (10_000, Event::Blocked(drill, blocked)),
            (10_000, Event::Started(life)),
            (13_000, Event::Cooled(id)),
            (15_000, Event::Started(drill)),
        ]
    );
    assert_eq!(ship.heat(), joules(5_000));
}

/// Entre deux paliers, la chaleur se fixe à la limite, sans alerte ni calcul sans fin.
#[test]
fn heat_settles_where_cooling_can_take_everything() {
    let mut ship = ship(circuit(1_000, &[(0, 500), (4_000, 2_000)], Some(4_000)));
    assert_eq!(ship.run(7), []);
    assert_eq!(ship.heat(), joules(3_500));
    assert_eq!(ship.run(1_000_000), []);
    assert_eq!(ship.heat(), joules(4_000));
    let state = ship.engine.circuit(ship.circuit).unwrap();
    assert_eq!((state.evacuated, state.load), (watts(1_000), watts(1_000)));
    assert!(!state.is_hot());
    // Une machine dont la limite est à l'équilibre peut travailler.
    let machine = ship.machine(cycle(0), Some(4_000));
    assert_eq!(ship.run(1_000_001), [(1_000_000_000, Event::Started(machine))]);

    ship.submit(1_000_002, Command::SetHeatLoad(ship.circuit, Power::default()));
    ship.submit(1_000_003, Command::SetHeatLoad(ship.circuit, Power::default()));
    let log = ship.run(1_000_009);
    assert_eq!(
        log,
        [(
            1_000_002_000,
            Event::HeatLoadChanged(ship.circuit, Power::default())
        )]
    );
    ship.run(1_000_020);
    assert_eq!(ship.heat(), Energy::default());
}

#[test]
fn a_hot_machine_can_still_be_maintained() {
    let mut ship = ship(Circuit {
        heat: joules(9_000),
        ..circuit(0, &[], Some(100))
    });
    let machine = ship.machine(cycle(10), Some(8_000));
    let care = Maintenance {
        limit: NonZeroU64::new(5).unwrap(),
        wear: 2,
        recipe: cycle(20),
        repair: None,
        from: ship.hold,
        to: ship.hold,
    };
    ship.engine.set_maintenance(machine, Some(care)).unwrap();
    ship.submit(3, Command::Maintain(machine));
    let log = ship.run(30);
    assert!(matches!(
        log[..],
        [
            (0, Event::Blocked(_, Blocked::Heat { .. })),
            (3_000, Event::MaintenanceStarted(_)),
            (13_000, Event::MaintenanceFinished(_)),
            (13_000, Event::Blocked(_, Blocked::Heat { .. })),
        ]
    ));
    assert_eq!(ship.heat(), joules(9_200));
    // Sans circuit, la chaleur ne compte plus.
    ship.engine.set_circuit(machine, None).unwrap();
    assert_eq!(ship.run(31), [(30_000, Event::Started(machine))]);
    assert_eq!(ship.heat(), joules(9_200));
}

/// Un cycle en cours garde son circuit, même si la machine en change.
#[test]
fn a_running_cycle_keeps_its_circuit() {
    let mut ship = ship(circuit(0, &[], None));
    let machine = ship.machine(cycle(100), None);
    let other = ship.engine.add_circuit(circuit(0, &[], None)).unwrap();
    ship.run(4);
    let link = HeatLink {
        circuit: other,
        limit: None,
    };
    ship.engine.set_circuit(machine, Some(link)).unwrap();
    ship.run(13);
    assert_eq!(ship.heat(), joules(1_000));
    let state = ship.engine.circuit(other).unwrap();
    assert_eq!((state.heat, state.produced), (joules(300), watts(100)));
}

#[test]
fn wrong_requests_are_refused_without_effect() {
    let mut ship = ship(circuit(10, &[(0, 5)], None));
    let machine = ship.machine(cycle(1), Some(1));
    let mut other = Engine::new(SimDuration::from_secs(1).unwrap());
    let unknown = [(); 2].map(|()| other.add_circuit(circuit(0, &[], None)).unwrap())[1];
    let absent = [(); 2].map(|()| other.add_machine(cycle(1), ship.hold, ship.hold))[1];
    let before = ship.engine.clone();
    let engine = &mut ship.engine;
    let link = |circuit| Some(HeatLink { circuit, limit: None });
    let wrong = steps(&[(5, 1), (5, 2)]);
    assert_eq!(
        engine.add_circuit(circuit(0, &[(0, 9), (1, 8)], None)),
        Err(Error::InvalidCooling)
    );
    assert_eq!(
        engine.set_circuit(machine, link(unknown)),
        Err(Error::UnknownCircuit)
    );
    assert_eq!(
        engine.set_circuit(absent, link(ship.circuit)),
        Err(Error::UnknownMachine)
    );
    assert_eq!(
        engine.set_heat_load(unknown, watts(1)),
        Err(Error::UnknownCircuit)
    );
    assert_eq!(
        engine.set_cooling(unknown, Vec::new()),
        Err(Error::UnknownCircuit)
    );
    assert_eq!(
        engine.set_cooling(ship.circuit, wrong.clone()),
        Err(Error::InvalidCooling)
    );
    assert_eq!(engine.circuit(unknown), None);
    for (command, error) in [
        (Command::SetHeatLoad(unknown, watts(1)), Error::UnknownCircuit),
        (
            Command::SetCooling {
                circuit: unknown,
                cooling: Vec::new(),
            },
            Error::UnknownCircuit,
        ),
        (
            Command::SetCooling {
                circuit: ship.circuit,
                cooling: wrong,
            },
            Error::InvalidCooling,
        ),
    ] {
        assert_eq!(engine.submit(SimTime(1), command), Err(error));
    }
    assert_eq!(*engine, before);
    // Trop de chaleur à la fois pour le calcul : la machine le dit.
    let huge = Recipe {
        heat: Some(Power::from_milliwatts(u64::MAX)),
        ..cycle(1)
    };
    let giants = [(); 2].map(|()| ship.machine(huge.clone(), None));
    ship.run(1);
    assert_eq!(
        ship.engine.machine(giants[1]),
        Some(Status::Blocked(Blocked::Overflow))
    );
}

/// Le découpage des avances ne change ni les dates ni la chaleur.
#[test]
fn cutting_the_advances_changes_nothing() {
    for seed in 0..40 {
        let mut random = Random::named(seed, "heat");
        let mut ship = ship(circuit(
            random.between(0, 300),
            &[(0, 100), (3_000, 700), (3_001, 900), (9_000, 1_500)],
            Some(random.between(0, 9_000)),
        ));
        for _ in 0..3 {
            let recipe = Recipe {
                duration: SimDuration::from_nanos(random.between(1, 9 * SECOND)).unwrap(),
                ..cycle(random.between(0, 900))
            };
            let limit = random.between(0, 10_000);
            ship.machine(recipe, Some(limit));
        }
        for _ in 0..10 {
            let second = random.between(1, 199);
            let command = if random.between(0, 1) == 0 {
                Command::SetHeatLoad(ship.circuit, watts(random.between(0, 1_200)))
            } else {
                let low = random.between(0, 500);
                Command::SetCooling {
                    circuit: ship.circuit,
                    cooling: steps(&[
                        (random.between(0, 50), low),
                        (4_000, low + random.between(0, 900)),
                    ]),
                }
            };
            ship.submit(second, command);
        }
        let (mut whole, mut cut) = (ship.engine.clone(), ship.engine);
        let (mut expected, mut found) = (Vec::new(), Vec::new());
        let end = SimTime(200 * SECOND);
        whole
            .run_until(end, |at, event| expected.push((at, event)))
            .unwrap();
        while cut.now() < end {
            let next = cut.now().0 + random.between(1, 3 * SECOND);
            cut.run_until(SimTime(next).min(end), |at, event| found.push((at, event)))
                .unwrap();
        }
        assert_eq!(found, expected, "seed {seed}");
        assert_eq!(cut, whole, "seed {seed}");
        assert!(expected.len() > 20, "seed {seed}");
    }
}

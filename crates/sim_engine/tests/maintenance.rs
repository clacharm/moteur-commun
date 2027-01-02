//! Une foreuse s'use, s'arrête, puis repart après un entretien.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroU64;

use sim_engine::{Command, Engine, Error, Event, SimDuration, SimTime};
use sim_industry::{Battery, Blocked, MachineId, Maintenance, Recipe, Status, Wear};
use sim_resources::{InventoryId, Line, Refusal, ResourceId};
use sim_units::{Energy, Power};

const SECOND: u64 = 1_000_000_000;
const ORE: ResourceId = ResourceId(1);
const PART: ResourceId = ResourceId(2);
const SCRAP: ResourceId = ResourceId(3);

struct Mine {
    engine: Engine,
    hold: InventoryId,
    drill: MachineId,
}

/// Un cycle : 10 s à 100 W pour un minerai. Un entretien, tous les trois cycles :
/// 30 s à 20 W, deux pièces consommées, un déchet.
fn mine(parts: u64) -> Mine {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let stores = engine.stores_mut();
    let hold = stores.add_inventory().unwrap();
    for (resource, amount) in [(ORE, 0), (PART, parts), (SCRAP, 0)] {
        stores.open(hold, resource, 1_000, amount).unwrap();
    }
    let drill = engine.add_machine(
        Recipe {
            inputs: Vec::new(),
            outputs: vec![(ORE, 1)],
            duration: SimDuration::from_secs(10).unwrap(),
            power: Power::from_watts(100).unwrap(),
            heat: None,
        },
        hold,
        hold,
    );
    engine.set_maintenance(drill, Some(care(hold, 0))).unwrap();
    Mine { engine, hold, drill }
}

fn care(hold: InventoryId, wear: u64) -> Maintenance {
    Maintenance {
        limit: NonZeroU64::new(3).unwrap(),
        wear,
        recipe: Recipe {
            inputs: vec![(PART, 2)],
            outputs: vec![(SCRAP, 1)],
            duration: SimDuration::from_secs(30).unwrap(),
            power: Power::from_watts(20).unwrap(),
            heat: None,
        },
        repair: None,
        from: hold,
        to: hold,
    }
}

impl Mine {
    fn run(&mut self, seconds: u64) -> Vec<(u64, Event)> {
        let mut log = Vec::new();
        self.engine
            .run_until(SimTime(seconds * SECOND), |at, event| {
                log.push((at.0 / SECOND, event));
            })
            .unwrap();
        log
    }

    fn maintain(&mut self, second: u64) {
        let command = Command::Maintain(self.drill);
        self.engine.submit(SimTime(second * SECOND), command).unwrap();
    }

    /// Minerai, pièces et déchets.
    fn stock(&self) -> [u64; 3] {
        [ORE, PART, SCRAP].map(|id| self.engine.stores().balance(self.hold, id).unwrap().total)
    }

    fn wear(&self) -> u64 {
        self.engine.wear(self.drill).unwrap().cycles
    }
}

#[test]
fn a_worn_machine_stops_until_its_maintenance() {
    let mut mine = mine(5);
    let drill = mine.drill;
    mine.maintain(50);
    let log = mine.run(45);
    // Le dernier cycle se termine et son minerai est gardé. La panne est signalée une fois.
    assert_eq!(
        log[log.len() - 2..],
        [
            (30, Event::Finished(drill)),
            (30, Event::Blocked(drill, Blocked::Worn))
        ]
    );
    assert_eq!(mine.engine.machine(drill), Some(Status::Blocked(Blocked::Worn)));
    assert_eq!(
        mine.engine.wear(drill),
        Some(Wear {
            cycles: 3,
            limit: NonZeroU64::new(3).unwrap()
        })
    );
    assert_eq!(mine.run(60), [(50, Event::MaintenanceStarted(drill))]);
    assert_eq!(
        mine.engine.machine(drill),
        Some(Status::Maintenance {
            since: SimTime(50 * SECOND),
            until: SimTime(80 * SECOND)
        })
    );
    assert_eq!(mine.stock(), [3, 5, 0]);
    assert_eq!(mine.engine.energy_used(), Energy::from_joules(3_000 + 200));
    assert_eq!(
        mine.run(80),
        [
            (80, Event::MaintenanceFinished(drill)),
            (80, Event::Started(drill))
        ]
    );
    assert_eq!((mine.stock(), mine.wear()), ([3, 3, 1], 0));
    mine.run(200);
    assert_eq!((mine.stock(), mine.wear()), ([6, 3, 1], 3));
}

#[test]
fn maintenance_waits_for_its_parts_and_for_the_cycle() {
    let mut mine = mine(1);
    let drill = mine.drill;
    mine.maintain(5);
    mine.maintain(7); // déjà demandé
    let log = mine.run(40);
    assert_eq!(log[1], (10, Event::Finished(drill)));
    assert!(
        matches!(
            log[2],
            (
                10,
                Event::Blocked(_, Blocked::Stores(Refusal::NotEnoughStock { .. }))
            )
        ),
        "{log:?}"
    );
    assert_eq!(log.len(), 3);
    let stores = mine.engine.stores_mut();
    let dock = stores.add_inventory().unwrap();
    stores.open(dock, PART, 1, 1).unwrap();
    stores.transfer(Line::new(dock, PART, 1), mine.hold).unwrap();
    assert_eq!(mine.run(41), [(40, Event::MaintenanceStarted(drill))]);
    mine.maintain(50); // déjà en cours
    let log = mine.run(100);
    assert_eq!(
        log[..2],
        [
            (70, Event::MaintenanceFinished(drill)),
            (70, Event::Started(drill))
        ]
    );
    assert_eq!((mine.stock(), mine.wear()), ([4, 0, 1], 3));
}

#[test]
fn a_stopped_or_finished_machine_can_be_maintained() {
    for finished in [false, true] {
        let mut mine = mine(2);
        let drill = mine.drill;
        mine.engine.set_cycles(drill, finished.then_some(1)).unwrap();
        mine.engine
            .submit(SimTime(5 * SECOND), Command::SetMachine(drill, finished))
            .unwrap();
        mine.maintain(20);
        let idle = Some(if finished { Status::Done } else { Status::Stopped });
        mine.run(15);
        assert_eq!(mine.engine.machine(drill), idle);
        let log = mine.run(100);
        assert_eq!(
            log,
            [
                (20, Event::MaintenanceStarted(drill)),
                (50, Event::MaintenanceFinished(drill))
            ]
        );
        assert_eq!((mine.engine.machine(drill), mine.wear()), (idle, 0));
    }
}

#[test]
fn maintenance_uses_the_battery_of_the_machine() {
    let mut mine = mine(2);
    let battery = mine.engine.add_battery(Battery {
        capacity: Energy::from_joules(3_000),
        charge: Energy::from_joules(3_000),
        recharge: Power::default(),
    });
    mine.engine.set_battery(mine.drill, Some(battery)).unwrap();
    mine.maintain(40);
    let plug = Command::SetRecharge(battery, Power::from_watts(10).unwrap());
    mine.engine.submit(SimTime(50 * SECOND), plug).unwrap();
    let log = mine.run(110);
    // 600 J à 10 W : prêt 60 s après le branchement.
    assert_eq!(log[log.len() - 1], (110, Event::MaintenanceStarted(mine.drill)));
    assert_eq!(mine.engine.energy_used(), Energy::default());
}

#[test]
fn a_used_machine_can_be_described_and_changed() {
    let mut mine = mine(2);
    let (drill, hold) = (mine.drill, mine.hold);
    mine.engine.set_maintenance(drill, Some(care(hold, 7))).unwrap();
    assert_eq!(mine.run(10), [(0, Event::Blocked(drill, Blocked::Worn))]);
    mine.maintain(20);
    mine.run(30);
    assert_eq!(
        mine.engine.set_maintenance(drill, None),
        Err(Error::MaintenanceRunning)
    );
    mine.run(51);
    mine.engine.set_maintenance(drill, None).unwrap();
    mine.run(200);
    assert_eq!(mine.stock(), [15, 0, 1]);
    assert_eq!(mine.engine.wear(drill), None);
    let at = SimTime(300 * SECOND);
    assert_eq!(
        mine.engine.submit(at, Command::Maintain(drill)),
        Err(Error::NoMaintenance)
    );
    let stranger = mine.engine.clone().add_machine(care(hold, 0).recipe, hold, hold);
    assert_eq!(
        mine.engine.submit(at, Command::Maintain(stranger)),
        Err(Error::UnknownMachine)
    );
    assert_eq!(
        mine.engine.set_maintenance(stranger, None),
        Err(Error::UnknownMachine)
    );
}

/// Une machine usée ne retient pas de pièces, même si elle garde d'habitude ses entrées.
#[test]
fn a_worn_machine_keeps_no_inputs() {
    let mut mine = mine(1);
    let press = Recipe {
        inputs: vec![(PART, 1)],
        ..care(mine.hold, 0).recipe
    };
    let worn = mine.engine.add_machine(press.clone(), mine.hold, mine.hold);
    mine.engine.set_keep_inputs(worn, true).unwrap();
    mine.engine
        .set_maintenance(worn, Some(care(mine.hold, 3)))
        .unwrap();
    let next = mine.engine.add_machine(press, mine.hold, mine.hold);
    assert!(mine.run(0).contains(&(0, Event::Started(next))));
}

/// Avant la panne, l'entretien est court. Après, la réparation est plus longue et plus chère.
#[test]
fn a_repair_can_cost_more_than_a_planned_maintenance() {
    for (asked, started, duration, parts) in [(15, 20, 30, 5), (25, 30, 90, 2), (40, 40, 90, 2)] {
        let mut mine = mine(7);
        let (drill, hold) = (mine.drill, mine.hold);
        let mut care = care(hold, 0);
        care.repair = Some(Recipe {
            inputs: vec![(PART, 5)],
            duration: SimDuration::from_secs(90).unwrap(),
            ..care.recipe.clone()
        });
        mine.engine.set_maintenance(drill, Some(care)).unwrap();
        mine.maintain(asked);
        let log = mine.run(started + duration);
        assert!(
            log.contains(&(started, Event::MaintenanceStarted(drill))),
            "{log:?}"
        );
        assert!(
            log.contains(&(started + duration, Event::MaintenanceFinished(drill))),
            "{log:?}"
        );
        assert_eq!((mine.stock()[1], mine.wear()), (parts, 0));
    }
}

/// Un robot qui change de minerai reste la même machine : son usure le suit.
#[test]
fn a_new_recipe_keeps_the_wear_and_waits_for_the_cycle() {
    let mut mine = mine(2);
    let (drill, hold) = (mine.drill, mine.hold);
    let melt = Recipe {
        inputs: vec![(ORE, 1)],
        outputs: vec![(SCRAP, 4)],
        duration: SimDuration::from_secs(5).unwrap(),
        power: Power::default(),
        heat: None,
    };
    let change = |recipe: &Recipe| Command::SetRecipe {
        machine: drill,
        recipe: recipe.clone(),
        from: hold,
        to: hold,
    };
    let at = |second| SimTime(second * SECOND);
    mine.engine.submit(at(12), change(&care(hold, 0).recipe)).unwrap();
    mine.engine.submit(at(15), change(&melt)).unwrap(); // remplace le précédent
    let log = mine.run(30);
    assert_eq!(
        log[3..],
        [
            (12, Event::RecipeChanged(drill)),
            (15, Event::RecipeChanged(drill)),
            (20, Event::Finished(drill)),
            (20, Event::Started(drill)),
            (25, Event::Finished(drill)),
            (25, Event::Blocked(drill, Blocked::Worn)),
        ]
    );
    // Deux minerais extraits à 100 W, puis un fondu sans énergie.
    assert_eq!((mine.stock(), mine.wear()), ([1, 2, 4], 3));
    assert_eq!(mine.engine.energy_used(), Energy::from_joules(2_000));

    // Pendant un entretien, la nouvelle recette attend aussi son tour.
    mine.maintain(40);
    let dig = Recipe {
        inputs: Vec::new(),
        outputs: vec![(ORE, 10)],
        ..melt.clone()
    };
    mine.engine.submit(at(50), change(&dig)).unwrap();
    mine.run(75);
    assert_eq!((mine.stock(), mine.wear()), ([11, 0, 5], 1));

    let stranger = mine.engine.clone().add_machine(dig.clone(), hold, hold);
    let command = Command::SetRecipe {
        machine: stranger,
        recipe: dig.clone(),
        from: hold,
        to: hold,
    };
    assert_eq!(mine.engine.submit(at(90), command), Err(Error::UnknownMachine));
    assert_eq!(
        mine.engine.set_recipe(stranger, dig, hold, hold),
        Err(Error::UnknownMachine)
    );
}

#[test]
fn a_new_recipe_wakes_a_blocked_machine() {
    let mut mine = mine(0);
    let (drill, hold) = (mine.drill, mine.hold);
    let recipe = care(hold, 0).recipe; // aucune pièce en stock
    let dig = Recipe {
        inputs: Vec::new(),
        ..recipe.clone()
    };
    mine.engine.set_recipe(drill, recipe, hold, hold).unwrap();
    assert!(matches!(mine.run(10)[..], [(0, Event::Blocked(..))]));
    mine.engine.set_recipe(drill, dig, hold, hold).unwrap();
    assert_eq!(mine.run(20), [(10, Event::Started(drill))]);
}

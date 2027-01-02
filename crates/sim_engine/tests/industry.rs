//! Tableau de réception du premier atelier : deux bois donnent un produit en 10 s à 1 000 W.
#![allow(clippy::unwrap_used)]

use sim_engine::{Command, Engine, Error, Event, SimDuration, SimTime};
use sim_industry::{Blocked, LOCALES, MachineId, Recipe, Status};
use sim_localization::Translations;
use sim_resources::{Balance, InventoryId, Line, Refusal, ResourceId};
use sim_units::{Energy, Power};

const SECOND: u64 = 1_000_000_000;
const WOOD: ResourceId = ResourceId(1);
const PRODUCT: ResourceId = ResourceId(2);

struct Shop {
    engine: Engine,
    yard: InventoryId,
    shelf: InventoryId,
    machines: Vec<MachineId>,
    log: Vec<(u64, Event)>,
}

impl Shop {
    fn new(wood: u64, room: u64, machines: usize) -> Self {
        let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
        let stores = engine.stores_mut();
        let (yard, shelf) = (stores.add_inventory().unwrap(), stores.add_inventory().unwrap());
        stores.open(yard, WOOD, 1_000, wood).unwrap();
        stores.open(shelf, PRODUCT, room, 0).unwrap();
        let recipe = Recipe {
            inputs: vec![(WOOD, 2)],
            outputs: vec![(PRODUCT, 1)],
            duration: SimDuration::from_secs(10).unwrap(),
            power: Power::from_watts(1_000).unwrap(),
            heat: None,
        };
        let machines = (0..machines)
            .map(|_| engine.add_machine(recipe.clone(), yard, shelf))
            .collect();
        Self {
            engine,
            yard,
            shelf,
            machines,
            log: Vec::new(),
        }
    }

    fn run(&mut self, seconds: u64) {
        let log = &mut self.log;
        self.engine
            .run_until(SimTime(seconds * SECOND), |at, event| {
                log.push((at.0 / SECOND, event));
            })
            .unwrap();
    }

    fn wood(&self) -> Balance {
        self.engine.stores().balance(self.yard, WOOD).unwrap()
    }

    fn products(&self) -> u64 {
        self.engine.stores().balance(self.shelf, PRODUCT).unwrap().total
    }

    fn blocked(&self) -> Blocked {
        match self.engine.machine(self.machines[0]) {
            Some(Status::Blocked(cause)) => cause,
            other => panic!("{other:?}"),
        }
    }

    fn count(&self, wanted: impl Fn(&Event) -> bool) -> usize {
        self.log.iter().filter(|(_, event)| wanted(event)).count()
    }
}

#[test]
fn balances_hold_at_every_second() {
    let mut shop = Shop::new(100, 50, 1);
    for second in 0..=500 {
        shop.run(second);
        let done = second / 10;
        assert_eq!(shop.products(), done, "{second} s");
        assert_eq!(shop.wood().total, 100 - 2 * done);
        assert_eq!(shop.wood().reserved, if second < 500 { 2 } else { 0 });
        assert_eq!(shop.engine.energy_used(), Energy::from_joules(1_000 * second));
    }
    assert!(matches!(
        shop.blocked(),
        Blocked::Stores(Refusal::NotEnoughStock { free: 0, .. })
    ));
    shop.run(600);
    assert_eq!(shop.engine.energy_used(), Energy::from_joules(500_000));
    assert_eq!(shop.count(|event| matches!(event, Event::Blocked(..))), 1);

    let mut direct = Shop::new(100, 50, 1);
    direct.run(600);
    assert_eq!(direct.log, shop.log);
}

#[test]
fn each_shortage_is_named_and_reserves_nothing() {
    let mut weak = Shop::new(100, 50, 1);
    weak.engine.set_power_limit(Some(Power::from_milliwatts(999_999)));
    let mut poor = Shop::new(1, 50, 1);
    let mut full = Shop::new(100, 1, 1);
    for shop in [&mut weak, &mut poor, &mut full] {
        shop.run(100);
    }
    assert!(matches!(weak.blocked(), Blocked::Power { .. }));
    assert_eq!((weak.wood().reserved, weak.products()), (0, 0));
    assert!(matches!(
        poor.blocked(),
        Blocked::Stores(Refusal::NotEnoughStock { .. })
    ));
    assert_eq!(poor.wood().reserved, 0);
    assert!(matches!(
        full.blocked(),
        Blocked::Stores(Refusal::NotEnoughRoom { .. })
    ));
    assert_eq!((full.wood().free(), full.products()), (98, 1));

    let texts = Translations::new("en", LOCALES.iter().chain(sim_resources::LOCALES).copied()).unwrap();
    assert_eq!(texts.problems(), []);
    for cause in [weak.blocked(), poor.blocked(), full.blocked(), Blocked::Overflow] {
        assert_ne!(texts.text("fr", cause.key(), &[]), cause.key());
    }
}

#[test]
fn a_cycle_starts_only_with_its_full_energy() {
    let mut shop = Shop::new(100, 50, 1);
    shop.engine.set_energy_budget(Some(Energy::from_joules(15_000)));
    shop.run(100);
    assert_eq!(shop.products(), 1);
    assert_eq!(shop.engine.energy_used(), Energy::from_joules(10_000));
    assert_eq!(
        shop.blocked(),
        Blocked::Energy {
            needed: Energy::from_joules(10_000),
            left: Energy::from_joules(5_000)
        }
    );
    shop.engine.set_energy_budget(None);
    shop.run(110);
    assert_eq!(shop.products(), 2);
}

#[test]
fn machines_share_in_creation_order() {
    let mut scarce = Shop::new(2, 2, 2);
    scarce.run(10);
    assert_eq!(scarce.products(), 1);
    assert_eq!(scarce.log[0], (0, Event::Started(scarce.machines[0])));
    assert!(matches!(scarce.log[1], (0, Event::Blocked(id, _)) if id == scarce.machines[1]));

    let mut enough = Shop::new(4, 2, 2);
    enough.engine.set_power_limit(Power::from_watts(2_000));
    enough.run(5);
    assert_eq!(enough.engine.power_used(), Power::from_watts(2_000).unwrap());
    enough.run(10);
    let [first, second] = enough.machines[..] else {
        panic!()
    };
    assert_eq!(
        enough.log[2..4],
        [(10, Event::Finished(first)), (10, Event::Finished(second))]
    );
    let seen = enough.log.len();
    enough.run(10);
    assert_eq!(enough.log.len(), seen);
}

#[test]
fn pause_step_and_resume_change_nothing() {
    let mut witness = Shop::new(100, 50, 1);
    witness.run(500);
    let mut shop = Shop::new(100, 50, 1);
    shop.run(155);
    shop.engine.pause();
    shop.run(400);
    assert_eq!(shop.engine.now(), SimTime(155 * SECOND));
    shop.engine.step(|_, _| {}).unwrap();
    assert_eq!(shop.engine.now(), SimTime(156 * SECOND));
    shop.engine.resume();
    shop.run(500);
    assert_eq!(shop.log, witness.log);
}

#[test]
fn stopping_lets_the_cycle_end() {
    let mut shop = Shop::new(100, 50, 1);
    let machine = shop.machines[0];
    for (second, enabled) in [(15, false), (35, true)] {
        shop.engine
            .submit(SimTime(second * SECOND), Command::SetMachine(machine, enabled))
            .unwrap();
    }
    shop.run(16);
    assert!(matches!(
        shop.engine.machine(machine),
        Some(Status::Running { .. })
    ));
    shop.run(30);
    assert_eq!(
        (shop.products(), shop.engine.machine(machine)),
        (2, Some(Status::Stopped))
    );
    shop.run(45);
    assert_eq!(shop.products(), 3);
    let mut other = Shop::new(1, 1, 3);
    assert_eq!(
        shop.engine.submit(
            SimTime(50 * SECOND),
            Command::SetMachine(other.machines.remove(2), true)
        ),
        Err(Error::UnknownMachine)
    );
}

#[test]
fn an_order_stops_after_its_cycles() {
    let mut shop = Shop::new(100, 50, 1);
    let machine = shop.machines[0];
    shop.engine.set_cycles(machine, Some(3)).unwrap();
    shop.run(200);
    assert_eq!(
        (shop.products(), shop.engine.machine(machine)),
        (3, Some(Status::Done))
    );
    assert_eq!(shop.wood().free(), 94);
    shop.engine.set_cycles(machine, Some(1)).unwrap();
    shop.run(300);
    assert_eq!(shop.products(), 4);
    shop.engine.set_cycles(machine, None).unwrap();
    shop.run(350);
    assert_eq!(shop.products(), 9);
    let stranger = Shop::new(1, 1, 3).machines[2];
    assert_eq!(shop.engine.set_cycles(stranger, None), Err(Error::UnknownMachine));
}

/// Deux lots attendent le même bois. Leur ordre est échangé au milieu d'un cycle.
#[test]
fn waiting_orders_can_be_swapped_during_a_cycle() {
    let mut shop = Shop::new(100, 50, 2);
    shop.engine.set_power_limit(Power::from_watts(1_000)); // un seul poste à la fois
    let (first, second) = (shop.machines[0], shop.machines[1]);
    for machine in [first, second] {
        shop.engine.set_cycles(machine, Some(3)).unwrap();
    }
    shop.engine
        .submit(SimTime(5 * SECOND), Command::SetPriority(first, 1))
        .unwrap();
    shop.run(70);
    let starts: Vec<_> = shop
        .log
        .iter()
        .filter_map(|(at, event)| match event {
            Event::Started(id) => Some((*at, *id)),
            _ => None,
        })
        .collect();
    assert_eq!(
        starts,
        [
            (0, first),
            (10, second),
            (20, second),
            (30, second),
            (40, first),
            (50, first)
        ]
    );
    assert!(shop.log.contains(&(5, Event::PriorityChanged(first, 1))));
    assert!(shop.log.contains(&(10, Event::Finished(first))));
}

#[test]
fn a_priority_set_before_the_start_decides_who_is_served() {
    let mut shop = Shop::new(2, 50, 2);
    shop.engine.set_priority(shop.machines[0], 7).unwrap();
    shop.run(10);
    assert_eq!(shop.log[0], (0, Event::Started(shop.machines[1])));
    // Répéter la même valeur ne produit aucun événement.
    shop.engine
        .submit(SimTime(11 * SECOND), Command::SetPriority(shop.machines[0], 7))
        .unwrap();
    let seen = shop.log.len();
    shop.run(12);
    assert_eq!(shop.log.len(), seen);
}

#[test]
fn the_size_of_an_order_changes_at_its_date() {
    let mut shop = Shop::new(100, 50, 1);
    let machine = shop.machines[0];
    for (second, cycles) in [(15, Some(1)), (55, None), (75, Some(0))] {
        shop.engine
            .submit(SimTime(second * SECOND), Command::SetCycles { machine, cycles })
            .unwrap();
    }
    shop.run(50);
    assert_eq!(
        (shop.products(), shop.engine.machine(machine)),
        (3, Some(Status::Done))
    );
    shop.run(100);
    // Redémarrage à 55 s, puis fin du cycle commencé à 75 s ou avant.
    assert_eq!(
        (shop.products(), shop.engine.machine(machine)),
        (5, Some(Status::Done))
    );
    assert!(shop.log.contains(&(55, Event::CyclesChanged(machine, None))));
    let stranger = Shop::new(1, 1, 3).machines[2];
    for command in [
        Command::SetPriority(stranger, 1),
        Command::SetKeepInputs(stranger, true),
        Command::SetCycles {
            machine: stranger,
            cycles: None,
        },
    ] {
        assert_eq!(
            shop.engine.submit(SimTime(200 * SECOND), command),
            Err(Error::UnknownMachine)
        );
    }
    assert_eq!(shop.engine.set_priority(stranger, 1), Err(Error::UnknownMachine));
}

/// Un outil unique : il est pris au début et rendu à la fin.
#[test]
fn two_recipes_share_one_tool() {
    let (tool, body, shaft) = (ResourceId(1), ResourceId(2), ResourceId(3));
    let mut engine = Engine::new(SimDuration::from_secs(60).unwrap());
    let stores = engine.stores_mut();
    let place = stores.add_inventory().unwrap();
    stores.open(place, tool, 2, 1).unwrap();
    stores.open(place, body, 1, 0).unwrap();
    stores.open(place, shaft, 1, 0).unwrap();
    for (product, minutes) in [(body, 20), (shaft, 10)] {
        let recipe = Recipe {
            inputs: vec![(tool, 1)],
            outputs: vec![(tool, 1), (product, 1)],
            duration: SimDuration::from_secs(minutes * 60).unwrap(),
            power: Power::default(),
            heat: None,
        };
        let machine = engine.add_machine(recipe, place, place);
        engine.set_cycles(machine, Some(1)).unwrap();
    }
    let mut ends = Vec::new();
    engine
        .run_until(SimTime(3_600 * SECOND), |at, event| {
            if matches!(event, Event::Finished(_)) {
                ends.push(at.0 / SECOND / 60);
            }
        })
        .unwrap();
    assert_eq!(ends, [20, 30]);
    assert_eq!(engine.stores().balance(place, tool).unwrap().free(), 1);
}

#[test]
fn a_delivery_wakes_a_blocked_machine() {
    let mut shop = Shop::new(0, 50, 1);
    let stores = shop.engine.stores_mut();
    let truck = stores.add_inventory().unwrap();
    stores.open(truck, WOOD, 10, 2).unwrap();
    let load = Line::new(truck, WOOD, 2);
    let first = shop
        .engine
        .submit(SimTime(7 * SECOND), Command::Transfer(load, shop.yard))
        .unwrap();
    let second = shop
        .engine
        .submit(SimTime(8 * SECOND), Command::Transfer(load, shop.yard))
        .unwrap();
    shop.run(17);
    let machine = shop.machines[0];
    assert!(matches!(shop.log[0], (0, Event::Blocked(..))));
    assert_eq!(
        shop.log[1..3],
        [(7, Event::Transferred(first)), (7, Event::Started(machine))]
    );
    assert!(matches!(shop.log[3], (8, Event::Refused(id, Refusal::NotEnoughStock { .. })) if id == second));
    assert_eq!(shop.log[4], (17, Event::Finished(machine)));
}

#[test]
fn every_language_file_is_listed() {
    let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../sim_industry/locales")).unwrap();
    assert_eq!(files.count(), LOCALES.len());
}

#[test]
fn appointments_happen_once_or_never() {
    let mut shop = Shop::new(0, 1, 0);
    let engine = &mut shop.engine;
    let (moved, kept) = (
        engine.schedule(SimTime(10 * SECOND)).unwrap(),
        engine.schedule(SimTime(12 * SECOND)).unwrap(),
    );
    assert!(engine.cancel(moved));
    assert!(!engine.cancel(moved));
    shop.run(20);
    assert_eq!(shop.log, [(12, Event::Due(kept))]);
    assert!(!shop.engine.cancel(kept));
    assert_eq!(shop.engine.schedule(SimTime(20 * SECOND)), Err(Error::ClosedTime));
}

#[test]
fn a_cycle_beyond_the_horizon_does_not_start() {
    let mut shop = Shop::new(100, 50, 1);
    shop.engine.stores_mut();
    shop.engine
        .submit(SimTime(5 * SECOND), Command::SetMachine(shop.machines[0], false))
        .unwrap();
    shop.run(20);
    shop.engine.run_until(SimTime(u64::MAX - 1), |_, _| {}).unwrap();
    shop.engine
        .submit(SimTime(u64::MAX), Command::SetMachine(shop.machines[0], true))
        .unwrap();
    shop.engine.run_until(SimTime(u64::MAX), |_, _| {}).unwrap();
    assert_eq!(shop.blocked(), Blocked::Overflow);
    assert_eq!(shop.wood().reserved, 0);
}

/// L'étagère accepte 50 produits, mais sa place commune n'en laisse entrer que deux.
#[test]
fn a_machine_waits_for_shared_space_and_restarts() {
    let mut shop = Shop::new(100, 50, 1);
    let (yard, shelf) = (shop.yard, shop.shelf);
    let stores = shop.engine.stores_mut();
    stores.open(yard, PRODUCT, 10, 0).unwrap();
    stores.set_unit_space(shelf, PRODUCT, 3).unwrap();
    stores.limit_space(shelf, 7).unwrap();
    shop.engine
        .submit(
            SimTime(35 * SECOND),
            Command::Transfer(Line::new(shelf, PRODUCT, 1), yard),
        )
        .unwrap();
    shop.run(30);
    assert_eq!(shop.products(), 2);
    assert_eq!(
        shop.blocked(),
        Blocked::Stores(Refusal::NotEnoughSpace {
            inventory: shelf,
            needed: 3,
            free: 1
        })
    );
    // Le départ d'un produit libère la place, et la machine repart aussitôt.
    shop.run(44);
    assert!(shop.log.contains(&(35, Event::Started(shop.machines[0]))));
    shop.run(45);
    assert_eq!(shop.products(), 2);
}

const AXLE: ResourceId = ResourceId(3);
const WHEEL: ResourceId = ResourceId(4);
const BENCH: ResourceId = ResourceId(5);

/// Un seul établi. Une voiture attend ses roues, une toupie veut les mêmes axes, et
/// les roues se fabriquent sur le même établi. Machines : voiture, toupie, roues.
fn toys(axles: u64, keep: bool) -> Shop {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let stores = engine.stores_mut();
    let (yard, shelf) = (stores.add_inventory().unwrap(), stores.add_inventory().unwrap());
    for (resource, amount) in [(AXLE, axles), (WHEEL, 0), (BENCH, 1), (WOOD, 2), (PRODUCT, 0)] {
        stores.open(yard, resource, 100, amount).unwrap();
    }
    stores.open(shelf, WHEEL, 100, 8).unwrap();
    let recipes: [(&[_], _); 3] = [
        (&[(AXLE, 2), (WHEEL, 4), (BENCH, 1)], (PRODUCT, 1)),
        (&[(AXLE, 1), (BENCH, 1)], (PRODUCT, 1)),
        (&[(WOOD, 2), (BENCH, 1)], (WHEEL, 4)),
    ];
    let machines: Vec<_> = recipes
        .into_iter()
        .map(|(inputs, output)| {
            let recipe = Recipe {
                inputs: inputs.to_vec(),
                outputs: vec![output, (BENCH, 1)],
                duration: SimDuration::from_secs(10).unwrap(),
                power: Power::from_watts(1).unwrap(),
                heat: None,
            };
            engine.add_machine(recipe, yard, yard)
        })
        .collect();
    engine.set_keep_inputs(machines[0], keep).unwrap();
    Shop {
        engine,
        yard,
        shelf,
        machines,
        log: Vec::new(),
    }
}

/// Départs : date et rang de la machine.
fn starts(shop: &Shop) -> Vec<(u64, usize)> {
    shop.log
        .iter()
        .filter_map(|(at, event)| match event {
            Event::Started(id) => Some((*at, shop.machines.iter().position(|known| known == id).unwrap())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_blocked_machine_can_keep_its_free_parts() {
    // Sans le réglage, la toupie prend les axes et la voiture n'est jamais faite.
    let mut shop = toys(2, false);
    shop.run(50);
    assert_eq!(starts(&shop), [(0, 1), (10, 1), (20, 2)]);
    // Avec lui, les axes attendent. L'établi reste libre pour fabriquer les roues.
    let mut shop = toys(2, true);
    shop.run(5);
    assert_eq!(
        shop.engine.machine(shop.machines[1]),
        Some(Status::Blocked(Blocked::Stores(Refusal::NotEnoughStock {
            needed: Line::new(shop.yard, AXLE, 1),
            free: 0
        })))
    );
    // Rien n'est réservé dans les stocks : ce sont les départs qui respectent l'ordre.
    assert_eq!(shop.engine.stores().balance(shop.yard, AXLE).unwrap().free(), 2);
    shop.run(50);
    assert_eq!(starts(&shop), [(0, 2), (10, 0)]);
}

#[test]
fn a_machine_keeps_only_what_it_needs_and_only_from_the_next_ones() {
    // Le troisième axe ne sert pas à la voiture.
    let mut shop = toys(3, true);
    shop.run(50);
    assert_eq!(starts(&shop), [(0, 1), (10, 2), (20, 0)]);
    // Une machine servie avant elle prend les axes.
    let mut shop = toys(2, true);
    shop.engine.set_priority(shop.machines[0], 1).unwrap();
    shop.run(50);
    assert_eq!(starts(&shop), [(0, 1), (10, 1), (20, 2)]);
}

#[test]
fn keeping_parts_changes_at_its_date() {
    let mut shop = toys(2, true);
    let car = shop.machines[0];
    shop.engine.set_cycles(shop.machines[2], Some(0)).unwrap();
    for second in [15, 16] {
        shop.engine
            .submit(SimTime(second * SECOND), Command::SetKeepInputs(car, false))
            .unwrap();
    }
    shop.run(20);
    assert_eq!(starts(&shop), [(15, 1)]);
    // Répéter la même valeur ne produit aucun événement.
    assert_eq!(
        shop.count(|event| *event == Event::KeepInputsChanged(car, false)),
        1
    );
    // Arrêtée, une machine ne garde rien.
    let mut shop = toys(2, true);
    shop.engine.set_cycles(shop.machines[2], Some(0)).unwrap();
    shop.engine
        .submit(SimTime(5 * SECOND), Command::SetMachine(shop.machines[0], false))
        .unwrap();
    shop.run(5);
    assert_eq!(starts(&shop), [(5, 1)]);
    let stranger = shop.machines[2];
    let mut empty = Engine::new(SimDuration::from_secs(1).unwrap());
    assert_eq!(empty.set_keep_inputs(stranger, true), Err(Error::UnknownMachine));
}

/// Deux machines gardent chacune ce que l'autre attend : la première est servie, puis la seconde.
#[test]
fn two_machines_that_keep_parts_never_block_each_other() {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let stores = engine.stores_mut();
    let (yard, reserve) = (stores.add_inventory().unwrap(), stores.add_inventory().unwrap());
    for resource in [AXLE, WHEEL] {
        stores.open(yard, resource, 100, 1).unwrap();
        stores.open(reserve, resource, 100, 50).unwrap();
    }
    stores.open(yard, PRODUCT, 100, 0).unwrap();
    let machines: Vec<_> = [[(AXLE, 2), (WHEEL, 1)], [(AXLE, 1), (WHEEL, 2)]]
        .into_iter()
        .map(|inputs| {
            let recipe = Recipe {
                inputs: inputs.to_vec(),
                outputs: vec![(PRODUCT, 1)],
                duration: SimDuration::from_secs(10).unwrap(),
                power: Power::from_watts(1).unwrap(),
                heat: None,
            };
            let machine = engine.add_machine(recipe, yard, yard);
            engine.set_keep_inputs(machine, true).unwrap();
            engine.set_cycles(machine, Some(1)).unwrap();
            machine
        })
        .collect();
    for (second, resource, amount) in [(5, AXLE, 1), (20, WHEEL, 2), (25, AXLE, 1)] {
        let line = Line::new(reserve, resource, amount);
        engine
            .submit(SimTime(second * SECOND), Command::Transfer(line, yard))
            .unwrap();
    }
    let mut shop = Shop {
        engine,
        yard,
        shelf: reserve,
        machines,
        log: Vec::new(),
    };
    shop.run(40);
    assert_eq!(starts(&shop), [(5, 0), (25, 1)]);
}

/// Un échange daté : les produits partent et le bois arrive à la même date, ou rien.
#[test]
fn a_dated_exchange_is_done_in_one_step() {
    let mut shop = Shop::new(10, 50, 1);
    let (yard, shelf) = (shop.yard, shop.shelf);
    let stores = shop.engine.stores_mut();
    stores.open(yard, PRODUCT, 10, 0).unwrap();
    stores.open(shelf, WOOD, 10, 0).unwrap();
    let exchange = |products| {
        Command::TransferAll(vec![
            (Line::new(yard, WOOD, 1), shelf),
            (Line::new(shelf, PRODUCT, products), yard),
        ])
    };
    let refused = shop.engine.submit(SimTime(15 * SECOND), exchange(2)).unwrap();
    let done = shop.engine.submit(SimTime(25 * SECOND), exchange(2)).unwrap();
    shop.run(15);
    assert!(shop.log.contains(&(
        15,
        Event::Refused(
            refused,
            Refusal::NotEnoughStock {
                needed: Line::new(shelf, PRODUCT, 2),
                free: 1
            }
        )
    )));
    assert_eq!(shop.engine.stores().balance(shelf, WOOD).unwrap().total, 0);
    shop.run(25);
    assert!(shop.log.contains(&(25, Event::Transferred(done))));
    assert_eq!(shop.engine.stores().balance(shelf, WOOD).unwrap().total, 1);
    assert_eq!(shop.products(), 0);
}

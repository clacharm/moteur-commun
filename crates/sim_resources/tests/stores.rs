//! Réservations concurrentes, refus sans effet et conservation.
#![allow(clippy::unwrap_used)]

use sim_localization::Translations;
use sim_resources::{InventoryId, LOCALES, Line, Refusal, ReservationId, ResourceId, Space, Stores};

const WOOD: ResourceId = ResourceId(1);
const CHAIR: ResourceId = ResourceId(2);

/// Deux lieux qui acceptent les deux ressources.
fn world(capacity: u64, wood: u64) -> (Stores, InventoryId, InventoryId) {
    let mut stores = Stores::default();
    let (a, b) = (stores.add_inventory().unwrap(), stores.add_inventory().unwrap());
    for place in [a, b] {
        stores
            .open(place, WOOD, capacity, if place == a { wood } else { 0 })
            .unwrap();
        stores.open(place, CHAIR, capacity, 0).unwrap();
    }
    (stores, a, b)
}

/// Le refus attendu, et aucun changement.
fn refused<T: std::fmt::Debug>(
    stores: &mut Stores,
    action: impl FnOnce(&mut Stores) -> Result<T, Refusal>,
) -> Refusal {
    let before = stores.clone();
    let refusal = action(stores).unwrap_err();
    assert_eq!(*stores, before);
    refusal
}

#[test]
fn last_piece_goes_to_the_first_order() {
    let (mut stores, a, _) = world(10, 1);
    let piece = [Line::new(a, WOOD, 1)];
    let job = stores.reserve(&piece, &[]).unwrap();
    assert_eq!(
        refused(&mut stores, |s| s.reserve(&piece, &[])),
        Refusal::NotEnoughStock {
            needed: piece[0],
            free: 0
        }
    );
    stores.release(job).unwrap();
    assert!(stores.reserve(&piece, &[]).is_ok());
}

#[test]
fn last_room_goes_to_the_first_load() {
    let (mut stores, _, b) = world(10, 0);
    let load = [Line::new(b, WOOD, 6)];
    let job = stores.reserve(&[], &load).unwrap();
    assert_eq!(
        refused(&mut stores, |s| s.reserve(&[], &load)),
        Refusal::NotEnoughRoom {
            needed: load[0],
            room: 4
        }
    );
    stores.complete(job).unwrap();
    assert_eq!(stores.balance(b, WOOD).unwrap().total, 6);
}

#[test]
fn a_missing_output_keeps_the_inputs_free() {
    let (mut stores, a, b) = world(10, 10);
    refused(&mut stores, |s| {
        s.reserve(&[Line::new(a, WOOD, 2)], &[Line::new(b, CHAIR, 11)])
    });
    assert_eq!(stores.balance(a, WOOD).unwrap().free(), 10);
}

#[test]
fn lines_of_the_same_stock_add_up() {
    let (mut stores, a, _) = world(10, 3);
    let line = Line::new(a, WOOD, 2);
    assert_eq!(
        refused(&mut stores, |s| s.reserve(&[line, line], &[])),
        Refusal::NotEnoughStock {
            needed: Line::new(a, WOOD, 4),
            free: 3
        }
    );
    let huge = Line::new(a, WOOD, u64::MAX);
    assert_eq!(
        refused(&mut stores, |s| s.reserve(&[huge, line], &[])),
        Refusal::Overflow
    );
}

#[test]
fn a_job_closes_once() {
    let (mut stores, a, _) = world(10, 3);
    let job = stores.reserve(&[Line::new(a, WOOD, 2)], &[]).unwrap();
    stores.complete(job).unwrap();
    assert_eq!(
        refused(&mut stores, |s| s.complete(job)),
        Refusal::UnknownReservation(job)
    );
    assert_eq!(
        refused(&mut stores, |s| s.release(job)),
        Refusal::UnknownReservation(job)
    );
    let next = stores.reserve(&[Line::new(a, WOOD, 1)], &[]).unwrap();
    assert_ne!(next, job);
}

#[test]
fn reserved_stock_and_promised_room_do_not_move() {
    let (mut stores, a, b) = world(10, 10);
    stores
        .reserve(&[Line::new(a, WOOD, 7)], &[Line::new(b, WOOD, 8)])
        .unwrap();
    assert!(matches!(
        refused(&mut stores, |s| s.transfer(Line::new(a, WOOD, 4), b)),
        Refusal::NotEnoughStock { free: 3, .. }
    ));
    assert!(matches!(
        refused(&mut stores, |s| s.transfer(Line::new(a, WOOD, 3), b)),
        Refusal::NotEnoughRoom { room: 2, .. }
    ));
    stores.transfer(Line::new(a, WOOD, 2), b).unwrap();
    assert_eq!(stores.balance(b, WOOD).unwrap().room(), 0);
}

#[test]
fn invalid_requests_are_named_and_translated() {
    let (mut stores, a, b) = world(10, 10);
    let mut other = Stores::default();
    let ghost = (0..3).map(|_| other.add_inventory().unwrap()).last().unwrap();
    let unknown = ResourceId(9);
    let refusals = [
        refused(&mut stores, |s| s.open(ghost, WOOD, 1, 0)),
        refused(&mut stores, |s| s.reserve(&[Line::new(a, unknown, 1)], &[])),
        refused(&mut stores, |s| s.open(a, WOOD, 1, 0)),
        refused(&mut stores, |s| s.reserve(&[Line::new(a, WOOD, 0)], &[])),
        refused(&mut stores, |s| s.reserve(&[], &[])),
        refused(&mut stores, |s| s.transfer(Line::new(a, WOOD, 0), b)),
        refused(&mut stores, |s| s.transfer(Line::new(a, WOOD, 1), a)),
        refused(&mut stores, |s| s.open(a, unknown, 1, 2)),
        refused(&mut stores, |s| s.transfer(Line::new(a, WOOD, 11), b)),
        refused(&mut stores, |s| {
            s.reserve(&[Line::new(a, WOOD, u64::MAX); 2], &[])
        }),
    ];
    let texts = Translations::new("en", LOCALES.iter().copied()).unwrap();
    assert_eq!(texts.problems(), []);
    for refusal in refusals {
        for language in ["en", "fr"] {
            assert_ne!(texts.text(language, refusal.key(), &[]), refusal.key());
        }
        assert!(refusal.to_string().starts_with(refusal.key()));
    }
}

#[test]
fn every_language_file_is_listed() {
    let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/locales")).unwrap();
    assert_eq!(files.count(), LOCALES.len());
}

/// Toutes les suites de cinq opérations sur un très petit monde.
#[test]
fn every_short_history_keeps_the_balances() {
    fn check(stores: &Stores, places: [InventoryId; 2], completed: u64) {
        let mut weight = 0;
        for place in places {
            for resource in [WOOD, CHAIR] {
                let balance = stores.balance(place, resource).unwrap();
                assert!(balance.reserved <= balance.total);
                assert!(balance.total + balance.promised <= balance.capacity);
                weight += balance.total * if resource == CHAIR { 2 } else { 1 };
                if stores.pending() == 0 {
                    assert_eq!((balance.reserved, balance.promised), (0, 0));
                }
            }
        }
        // Une chaise vaut deux bois : rien ne se crée ni ne se perd.
        assert_eq!(weight, 4, "after {completed} jobs");
    }
    fn explore(
        stores: &Stores,
        places: [InventoryId; 2],
        jobs: &[ReservationId],
        done: u64,
        depth: u32,
    ) -> u64 {
        check(stores, places, done);
        if depth == 0 {
            return 1;
        }
        let [a, b] = places;
        let mut seen = 0;
        for (from, to) in [(a, b), (b, a)] {
            let mut next = stores.clone();
            if next.transfer(Line::new(from, WOOD, 1), to).is_ok() {
                seen += explore(&next, places, jobs, done, depth - 1);
            }
            let mut next = stores.clone();
            if let Ok(job) = next.reserve(&[Line::new(from, WOOD, 2)], &[Line::new(to, CHAIR, 1)]) {
                seen += explore(&next, places, &[jobs, &[job]].concat(), done, depth - 1);
            }
        }
        for &job in jobs {
            let mut next = stores.clone();
            if next.complete(job).is_ok() {
                seen += explore(&next, places, jobs, done + 1, depth - 1);
            }
            let mut next = stores.clone();
            if next.release(job).is_ok() {
                seen += explore(&next, places, jobs, done, depth - 1);
            }
        }
        seen
    }
    let (stores, a, b) = world(4, 4);
    assert!(explore(&stores, [a, b], &[], 0, 5) > 100);
}

/// Une soute de 20 places : le bois en prend 1, une chaise en prend 3.
#[test]
fn resources_share_the_space_of_a_place() {
    let (mut stores, dock, hold) = world(100, 50);
    stores.set_unit_space(hold, CHAIR, 3).unwrap();
    stores.limit_space(hold, 20).unwrap();
    assert_eq!(stores.space(dock), None);
    stores.transfer(Line::new(dock, WOOD, 12), hold).unwrap();
    assert_eq!(
        stores.space(hold),
        Some(Space {
            capacity: 20,
            used: 12
        })
    );

    let chairs = |amount| [Line::new(hold, CHAIR, amount)];
    let full = |needed, free| Refusal::NotEnoughSpace {
        inventory: hold,
        needed,
        free,
    };
    assert_eq!(refused(&mut stores, |s| s.reserve(&[], &chairs(3))), full(9, 8));
    // Une entrée promise prend déjà sa place, et l'annuler la rend.
    let job = stores.reserve(&[], &chairs(2)).unwrap();
    assert_eq!(stores.space(hold).unwrap().free(), 2);
    let load = Line::new(dock, WOOD, 3);
    assert_eq!(refused(&mut stores, |s| s.transfer(load, hold)), full(3, 2));
    stores.release(job).unwrap();
    assert_eq!(stores.space(hold).unwrap().free(), 8);
    // La livraison ne change pas la place déjà comptée, le déchargement la rend.
    let job = stores.reserve(&[], &chairs(2)).unwrap();
    stores.complete(job).unwrap();
    assert_eq!(stores.space(hold).unwrap().used, 18);
    stores.transfer(Line::new(hold, WOOD, 12), dock).unwrap();
    assert_eq!(stores.space(hold).unwrap().used, 6);
}

#[test]
fn several_outputs_are_counted_together() {
    let (mut stores, _, hold) = world(100, 0);
    stores.limit_space(hold, 10).unwrap();
    let outputs = [Line::new(hold, WOOD, 6), Line::new(hold, CHAIR, 6)];
    assert!(stores.check(&[], &outputs[..1]).is_ok());
    assert!(matches!(
        refused(&mut stores, |s| s.reserve(&[], &outputs)),
        Refusal::NotEnoughSpace {
            needed: 12,
            free: 10,
            ..
        }
    ));
}

#[test]
fn a_space_too_small_for_its_content_is_refused() {
    let (mut stores, dock, hold) = world(100, 50);
    assert!(matches!(
        refused(&mut stores, |s| s.limit_space(dock, 49)),
        Refusal::NotEnoughSpace {
            needed: 50,
            free: 49,
            ..
        }
    ));
    stores.limit_space(dock, 50).unwrap();
    assert!(matches!(
        refused(&mut stores, |s| s.set_unit_space(dock, WOOD, 2)),
        Refusal::NotEnoughSpace { needed: 100, .. }
    ));
    let iron = ResourceId(3);
    assert!(matches!(
        refused(&mut stores, |s| s.open(dock, iron, 10, 1)),
        Refusal::NotEnoughSpace {
            needed: 1,
            free: 0,
            ..
        }
    ));
    assert_eq!(
        refused(&mut stores, |s| s.set_unit_space(dock, iron, 2)),
        Refusal::NotStored(dock, iron)
    );
    stores.set_unit_space(dock, WOOD, 0).unwrap();
    assert_eq!(stores.space(dock).unwrap().used, 0);
    stores.set_unit_space(dock, WOOD, 1).unwrap();
    // Des valeurs extrêmes sont refusées sans dépassement.
    stores.set_unit_space(hold, WOOD, u64::MAX).unwrap();
    stores.limit_space(hold, u64::MAX).unwrap();
    assert!(matches!(
        refused(&mut stores, |s| s.transfer(Line::new(dock, WOOD, 50), hold)),
        Refusal::NotEnoughSpace { needed: u64::MAX, .. }
    ));
    stores.transfer(Line::new(dock, WOOD, 1), hold).unwrap();
    assert_eq!(stores.space(hold).unwrap().free(), 0);
    let mut other = Stores::default();
    assert_eq!(
        refused(&mut other, |s| s.limit_space(hold, 1)),
        Refusal::UnknownInventory(hold)
    );
}

#[test]
fn grouped_transfers_are_all_done_or_none() {
    let (mut stores, dock, hold) = world(100, 50);
    stores.transfer(Line::new(dock, WOOD, 20), hold).unwrap();
    stores.limit_space(hold, 20).unwrap();
    let job = stores.reserve(&[], &[Line::new(dock, CHAIR, 8)]).unwrap();
    stores.complete(job).unwrap();
    let (unload, load) = (
        (Line::new(hold, WOOD, 8), dock),
        (Line::new(dock, CHAIR, 8), hold),
    );
    // La soute est pleine : il faut décharger avant de charger.
    assert!(matches!(
        refused(&mut stores, |s| s.transfer_all(&[load, unload])),
        Refusal::NotEnoughSpace {
            needed: 8,
            free: 0,
            ..
        }
    ));
    // Le dernier refus annule les deux premiers transferts.
    let missing = (Line::new(dock, CHAIR, 1), hold);
    assert!(matches!(
        refused(&mut stores, |s| s.transfer_all(&[unload, load, missing])),
        Refusal::NotEnoughStock { free: 0, .. }
    ));
    stores.transfer_all(&[unload, load]).unwrap();
    assert_eq!(stores.balance(hold, WOOD).unwrap().total, 12);
    assert_eq!(stores.balance(hold, CHAIR).unwrap().total, 8);
    assert_eq!(stores.space(hold).unwrap().free(), 0);
    let before = stores.clone();
    stores.transfer_all(&[]).unwrap();
    assert_eq!(stores, before);
}

#[test]
fn a_delivery_brings_in_what_fits() {
    let mut stores = Stores::default();
    let place = stores.add_inventory().unwrap();
    let (ice, fuel, other) = (ResourceId(1), ResourceId(2), ResourceId(3));
    stores.open(place, ice, 10, 4).unwrap();
    stores.open(place, fuel, 100, 0).unwrap();
    assert_eq!(stores.room_for(place, ice), Some(6));
    stores.set_unit_space(place, ice, 0).unwrap();
    stores.set_unit_space(place, fuel, 3).unwrap();
    stores.limit_space(place, 20).unwrap();
    // La glace ne prend pas de place commune ici : seule sa capacité compte.
    assert_eq!(
        (stores.room_for(place, ice), stores.room_for(place, fuel)),
        (Some(6), Some(6))
    );
    assert_eq!(stores.deliver(Line::new(place, ice, 9)), 6);
    assert_eq!(stores.deliver(Line::new(place, fuel, 5)), 5);
    assert_eq!(stores.deliver(Line::new(place, fuel, 5)), 1);
    assert_eq!(stores.balance(place, fuel).unwrap().total, 6);
    let before = stores.clone();
    assert_eq!(stores.deliver(Line::new(place, other, 5)), 0);
    assert_eq!(stores.room_for(place, other), None);
    assert_eq!(stores, before);
}

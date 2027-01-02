//! Marchés : la marchandise et l'argent changent de main ensemble.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroU64;

use sim_engine::{
    Command, Engine, Error, Event, Market, MarketId, PriceStep, Prices, Quote, Random, Shortfall, Side,
    SimDuration, SimTime, Trade,
};
use sim_resources::{InventoryId, Line, ResourceId};

const IRON: ResourceId = ResourceId(1);
const CREDIT: ResourceId = ResourceId(2);

fn steps(steps: &[(u64, u64)]) -> Vec<PriceStep> {
    steps
        .iter()
        .map(|&(from, price)| PriceStep { from, price })
        .collect()
}

fn prices(buys: &[(u64, u64)], sells: &[(u64, u64)]) -> Prices {
    Prices {
        buys: steps(buys),
        sells: steps(sells),
    }
}

struct Port {
    engine: Engine,
    dock: InventoryId,
    market: MarketId,
}

/// Un quai dont la réserve et la caisse sont au même endroit.
fn port(capacity: u64, stock: u64, money: u64, lot: u64, prices: Prices) -> Port {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let dock = place(&mut engine, (capacity, stock), (u64::MAX, money));
    let market = Market {
        place: dock,
        resource: IRON,
        till: dock,
        money: CREDIT,
        lot: NonZeroU64::new(lot).unwrap(),
        prices,
    };
    let market = engine.add_market(market).unwrap();
    Port { engine, dock, market }
}

/// Capacité et contenu, en fer puis en argent.
fn place(engine: &mut Engine, iron: (u64, u64), money: (u64, u64)) -> InventoryId {
    let stores = engine.stores_mut();
    let id = stores.add_inventory().unwrap();
    stores.open(id, IRON, iron.0, iron.1).unwrap();
    stores.open(id, CREDIT, money.0, money.1).unwrap();
    id
}

impl Port {
    fn client(&mut self, iron: u64, money: u64) -> InventoryId {
        place(&mut self.engine, (1_000_000, iron), (u64::MAX, money))
    }

    fn order(&self, client: InventoryId, side: Side, amount: u64) -> Trade {
        Trade {
            market: self.market,
            side,
            amount,
            limit: None,
            goods: client,
            purse: client,
            whole: false,
        }
    }

    fn held(&self, place: InventoryId) -> (u64, u64) {
        let total = |resource| self.engine.stores().balance(place, resource).unwrap().total;
        (total(IRON), total(CREDIT))
    }

    /// Fait les échanges un par un, à la date suivante, et vérifie chaque devis.
    fn trade(&mut self, trade: Trade) -> Quote {
        let expected = self.engine.quote(&trade).unwrap();
        let at = SimTime(self.engine.now().0 + 1);
        self.engine.submit(at, Command::Trade(trade)).unwrap();
        let mut answers = Vec::new();
        self.engine
            .run_until(at, |_, event| {
                if let Event::Traded(_, quote) = event {
                    answers.push(quote);
                }
            })
            .unwrap();
        assert_eq!(answers, [expected]);
        expected
    }
}

fn quote(amount: u64, total: u64, shortfall: Option<Shortfall>) -> Quote {
    Quote {
        amount,
        total,
        shortfall,
    }
}

/// Deux vendeurs offrent 15 t chacun à 120 crédits la tonne, pour 6 t de place.
#[test]
fn two_sellers_want_the_last_six_tonnes() {
    let mut port = port(20_000, 14_000, 5_000, 1_000, prices(&[(0, 120)], &[]));
    let sellers = [port.client(15_000, 0), port.client(15_000, 0)];
    for seller in sellers {
        let order = port.order(seller, Side::Sell, 15_000);
        port.engine.submit(SimTime(5), Command::Trade(order)).unwrap();
    }
    let mut answers = Vec::new();
    port.engine
        .run_until(SimTime(9), |at, event| {
            if let Event::Traded(_, quote) = event {
                answers.push((at.0, quote));
            }
        })
        .unwrap();
    let room = Some(Shortfall::Room);
    assert_eq!(answers, [(5, quote(6_000, 720, room)), (5, quote(0, 0, room))]);
    assert_eq!(port.held(sellers[0]), (9_000, 720));
    assert_eq!(port.held(sellers[1]), (15_000, 0));
    assert_eq!(port.held(port.dock), (20_000, 4_280));
}

#[test]
fn the_price_moves_during_a_large_trade() {
    let scale = prices(&[(0, 50), (10, 40), (20, 30)], &[(0, 60), (10, 50), (20, 40)]);
    let mut port = port(100, 5, 10_000, 1, scale);
    let client = port.client(50, 10_000);
    // 5 à 50, 10 à 40, puis 5 à 30.
    let sold = port.trade(port.order(client, Side::Sell, 20));
    assert_eq!(sold, quote(20, 250 + 400 + 150, None));
    // Au retour, chaque unité retrouve son palier.
    let bought = port.trade(port.order(client, Side::Buy, 20));
    assert_eq!(bought, quote(20, 5 * 40 + 10 * 50 + 5 * 60, None));
    assert_eq!(port.held(client), (50, 10_000 + 800 - 1_000));
    let market = port.engine.market(port.market).unwrap();
    let both = |stock| [Side::Sell, Side::Buy].map(|side| market.price(side, stock));
    assert_eq!(both(0), [Some(50), None]);
    assert_eq!(both(10), [Some(40), Some(60)]);
    assert_eq!(both(11), [Some(40), Some(50)]);
}

#[test]
fn every_limit_stops_the_trade_and_is_named() {
    let scale = || prices(&[(0, 50), (10, 40)], &[(0, 60), (10, 50)]);
    let mut port = port(40, 5, 400, 1, scale());
    let client = port.client(8, 130);
    let sell = port.order(client, Side::Sell, 30);
    let buy = port.order(client, Side::Buy, 30);
    let check = |port: &Port, trade: Trade, amount, total, cause| {
        let found = port.engine.quote(&trade).unwrap();
        assert_eq!(found, quote(amount, total, Some(cause)), "{trade:?}");
        // Tout ou rien : la même cause, et rien d'échangé.
        let whole = Trade { whole: true, ..trade };
        assert_eq!(port.engine.quote(&whole).unwrap(), quote(0, 0, Some(cause)));
    };
    check(&port, sell, 8, 5 * 50 + 3 * 40, Shortfall::Stock);
    let limited = |trade: Trade, limit| Trade {
        limit: Some(limit),
        ..trade
    };
    check(&port, limited(sell, 50), 5, 250, Shortfall::Price);
    check(&port, limited(sell, 51), 0, 0, Shortfall::Price);
    check(&port, buy, 2, 120, Shortfall::Money);
    check(&port, limited(buy, 59), 0, 0, Shortfall::Price);
    // La bourse du client n'a plus de place que pour 99 crédits.
    let small = place(&mut port.engine, (10, 10), (100, 1));
    check(
        &port,
        port.order(small, Side::Sell, 3),
        1,
        50,
        Shortfall::MoneyRoom,
    );
    check(&port, port.order(small, Side::Buy, 1), 0, 0, Shortfall::Room);
    // Un marché sans barème d'achat n'achète pas.
    port.engine
        .set_prices(port.market, prices(&[], &[(0, 60)]))
        .unwrap();
    check(&port, sell, 0, 0, Shortfall::Price);
    let whole = Trade {
        amount: 2,
        whole: true,
        ..buy
    };
    assert_eq!(port.trade(whole), quote(2, 120, None));
}

/// Ce qui est réservé par une machine n'est pas à vendre, mais compte dans le prix.
#[test]
fn a_trade_wakes_a_machine_and_respects_reservations() {
    let mut port = port(100, 10, 1_000, 1, prices(&[], &[(0, 9), (8, 5)]));
    let recipe = sim_industry::Recipe {
        inputs: vec![(IRON, 6)],
        outputs: vec![(CREDIT, 1)],
        duration: SimDuration::from_secs(10).unwrap(),
        power: sim_units::Power::default(),
        heat: None,
    };
    let client = port.client(0, 1_000);
    let waiting = port.engine.add_machine(recipe.clone(), client, client);
    port.engine.add_machine(recipe, port.dock, port.dock);
    port.engine.run_until(SimTime(1), |_, _| {}).unwrap();
    let order = port.order(client, Side::Buy, 6);
    let at = SimTime(2);
    port.engine.submit(at, Command::Trade(order)).unwrap();
    let mut log = Vec::new();
    port.engine.run_until(at, |_, event| log.push(event)).unwrap();
    assert!(
        matches!(log[0], Event::Traded(_, found) if found == quote(4, 2 * 5 + 2 * 9, Some(Shortfall::Stock))),
        "{log:?}"
    );
    let order = Trade { amount: 2, ..order };
    port.engine.stores_mut().deliver(Line::new(port.dock, IRON, 2));
    port.engine.submit(SimTime(3), Command::Trade(order)).unwrap();
    log.clear();
    port.engine
        .run_until(SimTime(3), |_, event| log.push(event))
        .unwrap();
    assert!(log.contains(&Event::Started(waiting)), "{log:?}");
}

#[test]
fn prices_change_at_a_date() {
    let mut port = port(100, 0, 1_000, 1, prices(&[(0, 5)], &[]));
    let client = port.client(10, 0);
    let new = prices(&[(0, 7)], &[(0, 8)]);
    for second in [2, 3] {
        let command = Command::SetPrices {
            market: port.market,
            prices: new.clone(),
        };
        port.engine.submit(SimTime(second), command).unwrap();
    }
    let mut log = Vec::new();
    port.engine
        .run_until(SimTime(4), |at, event| log.push((at.0, event)))
        .unwrap();
    assert_eq!(log, [(2, Event::PricesChanged(port.market))]);
    assert_eq!(port.engine.market(port.market).unwrap().prices, new);
    assert_eq!(port.trade(port.order(client, Side::Sell, 2)), quote(2, 14, None));
}

#[test]
fn what_makes_no_sense_is_refused() {
    let mut port = port(100, 0, 1_000, 1, prices(&[(0, 5)], &[]));
    let client = port.client(10, 0);
    let good = port.engine.market(port.market).unwrap().clone();
    let empty = port.engine.stores_mut().add_inventory().unwrap();
    for wrong in [
        prices(&[(0, 5), (0, 4)], &[]),
        prices(&[(5, 5), (1, 4)], &[]),
        prices(&[], &[(0, 5), (1, 6)]),
        prices(&[(0, 5)], &[(0, 4)]),
        // Le croisement n'apparaît qu'au second palier de vente.
        prices(&[(0, 5)], &[(0, 9), (30, 4)]),
    ] {
        let market = Market {
            prices: wrong.clone(),
            ..good.clone()
        };
        assert_eq!(port.engine.add_market(market), Err(Error::InvalidMarket));
        assert_eq!(
            port.engine.set_prices(port.market, wrong.clone()),
            Err(Error::InvalidMarket)
        );
        let command = Command::SetPrices {
            market: port.market,
            prices: wrong,
        };
        assert_eq!(port.engine.submit(SimTime(5), command), Err(Error::InvalidMarket));
    }
    let same = Market {
        money: IRON,
        ..good.clone()
    };
    assert_eq!(port.engine.add_market(same), Err(Error::InvalidMarket));
    for unknown in [
        Market {
            place: empty,
            ..good.clone()
        },
        Market {
            till: empty,
            ..good.clone()
        },
    ] {
        assert_eq!(port.engine.add_market(unknown), Err(Error::UnknownStock));
    }
    let order = port.order(client, Side::Sell, 1);
    for (goods, purse) in [(port.dock, client), (client, port.dock)] {
        let order = Trade {
            goods,
            purse,
            ..order
        };
        assert_eq!(port.engine.quote(&order), Err(Error::InvalidTrade));
        assert_eq!(
            port.engine.submit(SimTime(5), Command::Trade(order)),
            Err(Error::InvalidTrade)
        );
    }
    port.engine.add_market(good).unwrap();
    let second = port
        .engine
        .add_market(port.engine.market(port.market).unwrap().clone());
    let mut other = self::port(1, 0, 0, 1, prices(&[], &[]));
    let unknown = Trade {
        market: second.unwrap(),
        ..order
    };
    assert_eq!(unknown.market.number(), 2);
    assert_eq!(other.engine.quote(&unknown), Err(Error::UnknownMarket));
    assert_eq!(
        other.engine.set_prices(unknown.market, prices(&[], &[])),
        Err(Error::UnknownMarket)
    );
}

/// Parties au hasard : rien ne se crée, rien ne dépend du découpage, et découper une
/// vente ne rapporte jamais plus.
#[test]
fn nothing_is_created_and_splitting_never_pays() {
    for seed in 0..300 {
        let mut random = Random::named(seed, "market");
        // Prix décroissants, et un écart entre vente et achat.
        let (mut from, mut price) = (0, random.between(50, 400));
        let gap = random.between(0, 20);
        let mut scale = prices(&[], &[]);
        for _ in 0..random.between(1, 5) {
            scale.buys.push(PriceStep { from, price });
            scale.sells.push(PriceStep {
                from,
                price: price + gap,
            });
            from += random.between(1, 30);
            price -= random.between(0, price);
        }
        let capacity = random.between(20, 150);
        let stock = random.between(0, capacity);
        let lot = random.between(1, 60);
        let mut port = port(capacity, stock, random.between(0, 9_000), lot, scale);
        let client = port.client(random.between(0, 90), random.between(0, 3_000));
        let sum = |port: &Port| {
            let (dock, client) = (port.held(port.dock), port.held(client));
            (dock.0 + client.0, dock.1 + client.1)
        };
        let all = sum(&port);
        for _ in 0..12 {
            let side = if random.between(0, 1) == 0 {
                Side::Sell
            } else {
                Side::Buy
            };
            let order = Trade {
                limit: (random.between(0, 2) == 0).then(|| random.between(0, 300)),
                whole: random.between(0, 3) == 0,
                ..port.order(client, side, random.between(1, 80))
            };
            let before = port.held(client);
            let mut split = Port {
                engine: port.engine.clone(),
                ..port
            };
            let done = port.trade(order);
            assert_eq!(sum(&port), all, "seed {seed}");
            assert_eq!(done.shortfall.is_none(), done.amount == order.amount);
            let after = port.held(client);
            if side == Side::Sell {
                assert_eq!(
                    (before.0 - after.0, after.1 - before.1),
                    (done.amount, done.total)
                );
            } else {
                assert_eq!(
                    (after.0 - before.0, before.1 - after.1),
                    (done.amount, done.total)
                );
            }
            if done.amount > 1 {
                let first = random.between(1, done.amount - 1);
                let mut parts = Vec::new();
                for amount in [first, done.amount - first] {
                    parts.push(split.trade(Trade {
                        amount,
                        whole: false,
                        limit: None,
                        ..order
                    }));
                }
                let amount: u64 = parts.iter().map(|part| part.amount).sum();
                let total: u64 = parts.iter().map(|part| part.total).sum();
                if side == Side::Sell {
                    assert!(amount == done.amount && total <= done.total, "seed {seed}");
                } else if amount == done.amount {
                    assert!(total >= done.total, "seed {seed}");
                }
            }
            // L'aller-retour ne rapporte rien.
            if side == Side::Sell && done.amount > 0 {
                let mut back = Port {
                    engine: port.engine.clone(),
                    ..port
                };
                let paid = back.trade(back.order(client, Side::Buy, done.amount));
                assert!(
                    paid.amount < done.amount || paid.total >= done.total,
                    "seed {seed}"
                );
            }
        }
    }
}

/// Les plus grands nombres possibles ne débordent pas.
#[test]
fn the_largest_numbers_are_exact() {
    let mut port = port(u64::MAX, 0, u64::MAX, u64::MAX, prices(&[(0, u64::MAX)], &[]));
    let client = place(&mut port.engine, (u64::MAX, u64::MAX), (u64::MAX, 0));
    let sold = port.trade(port.order(client, Side::Sell, u64::MAX));
    assert_eq!(sold, quote(u64::MAX, u64::MAX, None));
}

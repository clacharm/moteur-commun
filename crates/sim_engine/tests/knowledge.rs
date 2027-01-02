//! Un observateur ne sait que ce qu'il a reçu, tel que c'était à l'émission.
#![allow(clippy::unwrap_used)]

use sim_engine::{
    Command, Engine, Error, Event, Facts, Market, MarketId, MarketView, Observation, ObserverId, PriceStep,
    Prices, Quote, Random, Shortfall, Side, SimDuration, SimTime, Subject, Trade,
};
use sim_industry::{Recipe, Status};
use sim_resources::{InventoryId, Line, ResourceId};
use sim_units::Power;

const SECOND: u64 = 1_000_000_000;
const IRON: ResourceId = ResourceId(1);
const CREDIT: ResourceId = ResourceId(2);

fn delay(seconds: u64) -> Option<SimDuration> {
    SimDuration::from_secs(seconds)
}

struct World {
    engine: Engine,
    station: InventoryId,
    ship: InventoryId,
    market: MarketId,
    player: ObserverId,
}

/// Une station avec 15 t de place, et un vaisseau qui en apporte 15 t.
fn world() -> World {
    let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
    let stores = engine.stores_mut();
    let [station, ship] = [(20_000, 5_000, 90_000), (20_000, 15_000, 0)].map(|(capacity, iron, money)| {
        let id = stores.add_inventory().unwrap();
        stores.open(id, IRON, capacity, iron).unwrap();
        stores.open(id, CREDIT, u64::MAX, money).unwrap();
        id
    });
    let steps = |prices: [(u64, u64); 2]| prices.map(|(from, price)| PriceStep { from, price }).to_vec();
    let market = engine
        .add_market(Market {
            place: station,
            resource: IRON,
            till: station,
            money: CREDIT,
            lot: 1_000.try_into().unwrap(),
            prices: Prices {
                buys: steps([(0, 120), (10_000, 90)]),
                sells: steps([(0, 130), (10_000, 100)]),
            },
        })
        .unwrap();
    let player = engine.add_observer();
    World {
        engine,
        station,
        ship,
        market,
        player,
    }
}

impl World {
    fn sale(&self) -> Trade {
        Trade {
            market: self.market,
            side: Side::Sell,
            amount: 15_000,
            limit: None,
            goods: self.ship,
            purse: self.ship,
            whole: false,
        }
    }

    fn submit(&mut self, second: u64, command: Command) {
        self.engine.submit(SimTime(second * SECOND), command).unwrap();
    }

    fn watch(&mut self, second: u64, subject: Subject, travel: u64) {
        let command = Command::Observe {
            observer: self.player,
            subject,
            delay: delay(travel),
        };
        self.submit(second, command);
    }

    fn run(&mut self, second: u64) -> Vec<(u64, Event)> {
        let mut log = Vec::new();
        self.engine
            .run_until(SimTime(second * SECOND), |at, event| {
                log.push((at.0 / SECOND, event));
            })
            .unwrap();
        log
    }

    /// Date d'émission et stock connu du marché.
    fn seen(&self) -> Option<(u64, u64)> {
        let known = self.engine.known(self.player, Subject::Market(self.market))?;
        let Facts::Market(view) = known.facts else {
            panic!("{known:?}");
        };
        Some((known.sent.0 / SECOND, view.stock))
    }
}

/// L'offre périmée : émise à 1 s, dépassée à 300 s, reçue à 601 s, corrigée à 900 s.
#[test]
fn a_captain_acts_on_a_stale_offer() {
    let mut world = world();
    let subject = Subject::Market(world.market);
    world.watch(1, subject, 600);
    let fill = Command::Trade(Trade {
        goods: world.engine.stores_mut().add_inventory().unwrap(),
        ..world.sale()
    });
    let Command::Trade(rival) = fill else {
        unreachable!();
    };
    let stores = world.engine.stores_mut();
    stores.open(rival.goods, IRON, 20_000, 15_000).unwrap();
    stores.open(rival.goods, CREDIT, u64::MAX, 0).unwrap();
    let rival = Trade {
        purse: rival.goods,
        ..rival
    };
    world.submit(300, Command::Trade(rival));
    world.watch(300, subject, 600);

    let sale = world.sale();
    let estimate = |world: &World| world.engine.estimate(world.player, &sale).unwrap();
    world.run(600);
    assert_eq!((world.seen(), estimate(&world)), (None, None));
    let log = world.run(601);
    let Some(&(
        601,
        Event::Observed {
            observation,
            latest: true,
        },
    )) = log.first()
    else {
        panic!("{log:?}");
    };
    assert_eq!(
        observation,
        Observation {
            observer: world.player,
            subject,
            sent: SimTime(SECOND),
            received: SimTime(601 * SECOND),
            facts: Facts::Market(MarketView {
                stock: 5_000,
                free: 5_000,
                room: 15_000,
                money: 90_000,
                money_room: u64::MAX - 90_000,
                buys: Some(120),
                sells: Some(130),
            }),
        }
    );
    // Le capitaine croit tout vendre ; le quai est plein.
    let hoped = Quote {
        amount: 15_000,
        total: 5 * 120 + 10 * 90,
        shortfall: None,
    };
    assert_eq!(estimate(&world), Some(hoped));
    world.submit(899, Command::Trade(sale));
    let log = world.run(899);
    let refused = Quote {
        amount: 0,
        total: 0,
        shortfall: Some(Shortfall::Room),
    };
    assert!(
        matches!(log[..], [(899, Event::Traded(_, found))] if found == refused),
        "{log:?}"
    );
    assert_eq!(world.seen(), Some((1, 5_000)));
    world.run(900);
    assert_eq!(world.seen(), Some((300, 20_000)));
    assert_eq!(estimate(&world), Some(refused));
}

/// L'estimation suit les barèmes de l'émission, même si le marché les a changés.
#[test]
fn an_estimate_uses_the_prices_of_that_time() {
    let mut world = world();
    let subject = Subject::Market(world.market);
    world.engine.observe(world.player, subject, None).unwrap();
    let before = world.engine.quote(&world.sale()).unwrap();
    world.engine.set_prices(world.market, Prices::default()).unwrap();
    assert_eq!(world.engine.quote(&world.sale()).unwrap().amount, 0);
    assert_eq!(
        world.engine.estimate(world.player, &world.sale()),
        Ok(Some(before))
    );
    let back = Trade {
        side: Side::Buy,
        amount: 10,
        ..world.sale()
    };
    let estimate = world.engine.estimate(world.player, &back).unwrap().unwrap();
    assert_eq!((estimate.amount, estimate.shortfall), (0, Some(Shortfall::Money)));
}

#[test]
fn an_older_message_never_replaces_a_newer_one() {
    let mut world = world();
    let subject = Subject::Stock {
        place: world.station,
        resource: IRON,
    };
    world.watch(1, subject, 50);
    world.submit(
        2,
        Command::Transfer(Line::new(world.ship, IRON, 1_000), world.station),
    );
    // À date d'émission égale, l'ordre des demandes compte.
    world.watch(2, subject, 9);
    let latest = |log: Vec<(u64, Event)>| -> Vec<_> {
        log.into_iter()
            .filter_map(|(at, event)| match event {
                Event::Observed { observation, latest } => Some((at, observation.sent.0 / SECOND, latest)),
                _ => None,
            })
            .collect()
    };
    let log = world.run(60);
    assert_eq!(latest(log), [(11, 2, true), (51, 1, false)]);
    let known = world.engine.known(world.player, subject).unwrap();
    let facts = Facts::Stock {
        total: 6_000,
        free: 6_000,
        room: 14_000,
    };
    assert_eq!((known.sent, known.facts), (SimTime(2 * SECOND), facts));
}

/// Réagir à une panne : l'observation part de la date où l'application la demande.
#[test]
fn a_machine_is_observed_between_two_advances() {
    let mut world = world();
    let recipe = Recipe {
        inputs: vec![(IRON, 5_000)],
        outputs: Vec::new(),
        duration: SimDuration::from_secs(10).unwrap(),
        power: Power::default(),
        heat: None,
    };
    let machine = world.engine.add_machine(recipe, world.station, world.station);
    let subject = Subject::Machine(machine);
    let foreman = world.engine.add_observer();
    world.run(10);
    world.engine.observe(world.player, subject, None).unwrap();
    world.engine.observe(foreman, subject, delay(5)).unwrap();
    let status = |world: &World, observer| world.engine.known(observer, subject).map(|known| known.facts);
    let facts = status(&world, world.player);
    assert!(
        matches!(facts, Some(Facts::Machine(Status::Blocked(_)))),
        "{facts:?}"
    );
    assert_eq!(status(&world, foreman), None);
    assert_eq!(world.run(20).len(), 1);
    assert_eq!(status(&world, foreman), facts);
    // Chacun ne sait que ce qu'il a reçu.
    world.watch(21, Subject::Market(world.market), 0);
    world.run(21);
    assert_eq!(world.engine.observations(world.player).count(), 2);
    assert_eq!(world.engine.observations(foreman).count(), 1);
}

#[test]
fn unknown_observers_and_subjects_are_refused() {
    let mut world = world();
    let mut other = self::world();
    let stranger = (other.engine.add_observer(), other.engine.add_observer()).1;
    assert_eq!(stranger.number(), 2);
    let market = other
        .engine
        .market(other.market)
        .cloned()
        .map(|market| other.engine.add_market(market).unwrap())
        .unwrap();
    let recipe = Recipe {
        inputs: Vec::new(),
        outputs: vec![(IRON, 1)],
        duration: SimDuration::from_secs(1).unwrap(),
        power: Power::default(),
        heat: None,
    };
    let machine = other.engine.add_machine(recipe, other.ship, other.ship);
    let known = Subject::Market(world.market);
    for (observer, subject, error) in [
        (stranger, known, Error::UnknownObserver),
        (world.player, Subject::Market(market), Error::UnknownMarket),
        (world.player, Subject::Machine(machine), Error::UnknownMachine),
        (
            world.player,
            Subject::Stock {
                place: world.ship,
                resource: ResourceId(9),
            },
            Error::UnknownStock,
        ),
    ] {
        let before = world.engine.clone();
        assert_eq!(world.engine.observe(observer, subject, None), Err(error));
        let command = Command::Observe {
            observer,
            subject,
            delay: None,
        };
        assert_eq!(world.engine.submit(SimTime(5), command), Err(error));
        assert_eq!(world.engine.known(observer, subject), None);
        assert_eq!(world.engine, before);
    }
    let sale = world.sale();
    assert_eq!(
        world.engine.estimate(stranger, &sale),
        Err(Error::UnknownObserver)
    );
    let own = Trade {
        goods: world.station,
        ..sale
    };
    assert_eq!(
        world.engine.estimate(world.player, &own),
        Err(Error::InvalidTrade)
    );
    // Au-delà de la dernière date, le message est perdu.
    let endless = SimDuration::from_nanos(u64::MAX);
    world.run(1);
    world.engine.observe(world.player, known, endless).unwrap();
    world.run(1_000);
    assert_eq!(world.seen(), None);
}

/// Regarder ne change rien au monde, et rien ne dépend du découpage.
#[test]
fn observing_changes_nothing_else() {
    for seed in 0..80 {
        let mut random = Random::named(seed, "knowledge");
        let mut watched = world();
        let mut blind = world();
        let subjects = [
            Subject::Market(watched.market),
            Subject::Stock {
                place: watched.ship,
                resource: CREDIT,
            },
        ];
        for _ in 0..30 {
            let second = random.between(1, 99);
            let trade = Trade {
                side: if random.between(0, 1) == 0 {
                    Side::Sell
                } else {
                    Side::Buy
                },
                amount: random.between(1, 6_000),
                ..watched.sale()
            };
            watched.submit(second, Command::Trade(trade));
            blind.submit(second, Command::Trade(trade));
            let subject = subjects[usize::from(random.between(0, 1) == 0)];
            watched.watch(random.between(1, 99), subject, random.between(0, 60));
        }
        let mut cut = watched.engine.clone();
        let (mut expected, mut found) = (Vec::new(), Vec::new());
        let end = SimTime(200 * SECOND);
        watched
            .engine
            .run_until(end, |at, event| expected.push((at, event)))
            .unwrap();
        while cut.now() < end {
            let next = cut.now().0 + random.between(1, 9 * SECOND);
            cut.run_until(SimTime(next).min(end), |at, event| found.push((at, event)))
                .unwrap();
        }
        assert_eq!(found, expected, "seed {seed}");
        assert_eq!(cut, watched.engine, "seed {seed}");
        blind.engine.run_until(end, |_, _| {}).unwrap();
        assert_eq!(blind.engine.stores(), watched.engine.stores(), "seed {seed}");
        let last = expected.iter().rev().find_map(|(_, event)| match event {
            Event::Observed {
                observation,
                latest: true,
            } if observation.subject == subjects[0] => Some(*observation),
            _ => None,
        });
        assert_eq!(watched.engine.known(watched.player, subjects[0]).copied(), last);
    }
}

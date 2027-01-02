//! Scénarios : l'état de départ d'une simulation, décrit dans un fichier TOML.
//!
//! Le fichier cite les ressources et les recettes d'un catalogue déjà lu. Ses
//! erreurs ont la même forme que celles des contenus : fichier, ligne et champ.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use sim_content::reader::{Reader, is_key, join};
use sim_content::{Catalog, Diagnostic, Problem};
use sim_engine::{
    Alarm, AlarmId, Command, Engine, Error, Lot, Market, MarketId, ObserverId, PriceStep, Prices, Random,
    Side, SimDuration, SimTime, Source, SourceId, Subject, Trade,
};
use sim_industry::{
    Battery, BatteryId, Circuit, CircuitId, CoolingStep, HeatLink, MachineId, Maintenance, Recipe, is_cooling,
};
use sim_resources::{InventoryId, Line, Refusal, ResourceId};
use sim_units::{Energy, Power};
use toml::de::DeTable;

const KEY: &str = "a key such as \"workshop:plank\"";

/// Textes des erreurs propres aux scénarios, un fichier par langue, pour
/// `sim_localization`. S'ajoutent à ceux de `sim_content`.
pub const LOCALES: &[&str] = &[
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

/// Clés du scénario et identifiants correspondants dans le moteur. Ils restent
/// valables après une sauvegarde : l'application peut les garder dans son état.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Names {
    /// Lieux de stockage.
    pub inventories: BTreeMap<String, InventoryId>,
    /// Machines.
    pub machines: BTreeMap<String, MachineId>,
    /// Batteries. Absentes des noms enregistrés avant leur arrivée.
    #[serde(default)]
    pub batteries: BTreeMap<String, BatteryId>,
    /// Circuits thermiques. Absents des noms enregistrés avant leur arrivée.
    #[serde(default)]
    pub circuits: BTreeMap<String, CircuitId>,
    /// Sources d'arrivages. Absentes des noms enregistrés avant leur arrivée.
    #[serde(default)]
    pub sources: BTreeMap<String, SourceId>,
    /// Marchés. Absents des noms enregistrés avant leur arrivée.
    #[serde(default)]
    pub markets: BTreeMap<String, MarketId>,
    /// Observateurs. Absents des noms enregistrés avant leur arrivée.
    #[serde(default)]
    pub observers: BTreeMap<String, ObserverId>,
    /// Seuils surveillés. Absents des noms enregistrés avant leur arrivée.
    #[serde(default)]
    pub alarms: BTreeMap<String, AlarmId>,
}

/// Scénario vérifié. Pour rejouer depuis le début, copier son moteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    /// Clé du scénario.
    pub key: String,
    /// Simulation à la date 0, prête à avancer.
    pub engine: Engine,
    /// Noms des lieux, des machines, des batteries, des circuits, des sources, des marchés,
    /// des observateurs et des seuils surveillés.
    pub names: Names,
}

impl Scenario {
    /// Lit un scénario déjà chargé en mémoire, avec le nom de son fichier.
    ///
    /// # Errors
    /// Renvoie toutes les erreurs trouvées, triées par ligne.
    pub fn load(file: &str, text: &str, catalog: &Catalog) -> Result<Self, Vec<Diagnostic>> {
        let mut problems = Vec::new();
        let scenario = Builder {
            reader: Reader::new(file, text, &mut problems),
            catalog,
            places: BTreeMap::new(),
            machines: BTreeMap::new(),
            batteries: BTreeMap::new(),
            circuits: BTreeMap::new(),
            sources: BTreeMap::new(),
            markets: BTreeMap::new(),
            observers: BTreeMap::new(),
            alarms: BTreeMap::new(),
        }
        .scenario();
        match scenario {
            Some(scenario) if problems.is_empty() => Ok(scenario),
            _ => {
                problems.sort();
                Err(problems)
            }
        }
    }
}

/// Table en cours de lecture, avec sa position et son chemin.
#[derive(Clone, Copy)]
struct Item<'t> {
    table: &'t DeTable<'t>,
    at: usize,
    path: &'t str,
}

/// Les objets dont la description est fausse restent connus par leur clé, pour
/// ne pas signaler aussi chaque endroit qui les cite.
struct Builder<'a> {
    reader: Reader<'a>,
    catalog: &'a Catalog,
    places: BTreeMap<String, (usize, Option<InventoryId>)>,
    machines: BTreeMap<String, (usize, Option<MachineId>)>,
    batteries: BTreeMap<String, (usize, Option<BatteryId>)>,
    circuits: BTreeMap<String, (usize, Option<CircuitId>)>,
    sources: BTreeMap<String, (usize, Option<SourceId>)>,
    markets: BTreeMap<String, (usize, Option<MarketId>)>,
    observers: BTreeMap<String, (usize, Option<ObserverId>)>,
    alarms: BTreeMap<String, (usize, Option<AlarmId>)>,
}

impl Builder<'_> {
    fn scenario(mut self) -> Option<Scenario> {
        let root = self.reader.root()?;
        let top = Item {
            table: &root,
            at: 0,
            path: "",
        };
        self.reader.only(
            &root,
            "",
            &[
                "schema_version",
                "id",
                "step_seconds",
                "power_limit_w",
                "energy_budget_j",
                "inventories",
                "batteries",
                "circuits",
                "machines",
                "sources",
                "markets",
                "observers",
                "alarms",
                "commands",
            ],
        );
        let key = self.key(top, "id");
        let step = self.optional(top, "step_seconds", SimDuration::from_secs);
        let mut engine = Engine::new(step.or_else(|| SimDuration::from_secs(1))?);
        engine.set_power_limit(self.optional(top, "power_limit_w", Power::from_watts));
        engine.set_energy_budget(
            self.optional(top, "energy_budget_j", |value| Some(Energy::from_joules(value))),
        );
        for (at, path, table) in self.reader.tables(&root, "", "inventories") {
            let path = &path;
            self.inventory(Item { table, at, path }, &mut engine);
        }
        for (at, path, table) in self.reader.tables(&root, "", "batteries") {
            let path = &path;
            self.battery(Item { table, at, path }, &mut engine);
        }
        for (at, path, table) in self.reader.tables(&root, "", "circuits") {
            let path = &path;
            self.circuit(Item { table, at, path }, &mut engine);
        }
        for (at, path, table) in self.reader.tables(&root, "", "machines") {
            let path = &path;
            self.machine(Item { table, at, path }, &mut engine);
        }
        for (at, path, table) in self.reader.tables(&root, "", "sources") {
            let path = &path;
            self.source(Item { table, at, path }, &mut engine);
        }
        for (at, path, table) in self.reader.tables(&root, "", "markets") {
            let path = &path;
            self.market(Item { table, at, path }, &mut engine);
        }
        for (at, path, table) in self.reader.tables(&root, "", "observers") {
            let item = Item {
                table,
                at,
                path: &path,
            };
            self.reader.only(table, &path, &["id"]);
            if let Some(key) = self.key(item, "id") {
                let id = Some(engine.add_observer());
                self.declare(item, &key, |builder| &mut builder.observers, id);
            }
        }
        for (at, path, table) in self.reader.tables(&root, "", "alarms") {
            let item = Item {
                table,
                at,
                path: &path,
            };
            let key = self.key(item, "id");
            let id = self.alarm(item, "id").and_then(|alarm| {
                let id = engine.add_alarm(alarm).ok();
                if id.is_none() {
                    self.expected(item, "resource", "an inventory that accepts this resource");
                }
                id
            });
            if let Some(key) = key {
                self.declare(item, &key, |builder| &mut builder.alarms, id);
            }
        }
        for (at, path, table) in self.reader.tables(&root, "", "commands") {
            let path = &path;
            self.command(Item { table, at, path }, &mut engine);
        }
        Some(Scenario {
            key: key?,
            engine,
            names: Names {
                inventories: known(self.places),
                machines: known(self.machines),
                batteries: known(self.batteries),
                circuits: known(self.circuits),
                sources: known(self.sources),
                markets: known(self.markets),
                observers: known(self.observers),
                alarms: known(self.alarms),
            },
        })
    }

    fn inventory(&mut self, item: Item<'_>, engine: &mut Engine) {
        self.reader
            .only(item.table, item.path, &["id", "capacity", "stocks"]);
        let id = engine.stores_mut().add_inventory().ok();
        if let Some(key) = self.key(item, "id") {
            self.declare(item, &key, |builder| &mut builder.places, id);
        }
        let shared = item
            .table
            .contains_key("capacity")
            .then(|| self.optional(item, "capacity", Some));
        for (at, path, table) in self.reader.tables(item.table, item.path, "stocks") {
            let path = &path;
            let stock = Item { table, at, path };
            self.reader
                .only(table, path, &["resource", "capacity", "quantity", "unit_space"]);
            let resource = self.resource(stock);
            // Avec une place commune, la limite propre à une ressource est facultative.
            let capacity = if shared.is_some() && !table.contains_key("capacity") {
                Some(u64::MAX)
            } else {
                self.reader.number(table, at, path, "capacity", Some)
            };
            let unit_space = self.optional(stock, "unit_space", Some).unwrap_or(1);
            let quantity = self.optional(stock, "quantity", Some).unwrap_or(0);
            let (Some(id), Some(resource), Some(capacity)) = (id, resource, capacity) else {
                continue;
            };
            let stores = engine.stores_mut();
            let opened = stores
                .open(id, resource, capacity, quantity)
                .and_then(|()| stores.set_unit_space(id, resource, unit_space));
            let refused = match opened {
                Ok(()) => continue,
                Err(Refusal::AlreadyStored(..)) => {
                    ("resource", "a resource not yet listed in this inventory")
                }
                Err(_) => ("quantity", "a quantity within the capacity"),
            };
            self.expected(stock, refused.0, refused.1);
        }
        if let (Some(id), Some(shared)) = (id, shared.flatten())
            && engine.stores_mut().limit_space(id, shared).is_err()
        {
            self.expected(item, "capacity", "a capacity that holds all the stocks");
        }
    }

    /// Sans `charge_j`, la batterie est pleine. Sans `recharge_w`, elle est débranchée. Sans
    /// `recharge_priority`, sa recharge a sa propre source.
    fn battery(&mut self, item: Item<'_>, engine: &mut Engine) {
        self.reader.only(
            item.table,
            item.path,
            &["id", "capacity_j", "charge_j", "recharge_w", "recharge_priority"],
        );
        let key = self.key(item, "id");
        let joules = |value| Some(Energy::from_joules(value));
        let capacity = self
            .reader
            .number(item.table, item.at, item.path, "capacity_j", joules);
        let charge = self.optional(item, "charge_j", joules);
        let recharge = self
            .optional(item, "recharge_w", Power::from_watts)
            .unwrap_or_default();
        let priority = self.optional(item, "recharge_priority", |value| u32::try_from(value).ok());
        let id = capacity.map(|capacity| {
            if charge.is_some_and(|charge| charge > capacity) {
                self.expected(item, "charge_j", "a charge within the capacity");
            }
            let id = engine.add_battery(Battery {
                capacity,
                charge: charge.unwrap_or(capacity),
                recharge,
            });
            (id, engine.set_recharge_priority(id, priority))
        });
        let id = id.and_then(|(id, shared)| shared.is_ok().then_some(id));
        if let Some(key) = key {
            self.declare(item, &key, |builder| &mut builder.batteries, id);
        }
    }

    /// Sans `heat_j` ni `load_w`, le circuit est froid et ne reçoit que la chaleur des machines.
    fn circuit(&mut self, item: Item<'_>, engine: &mut Engine) {
        self.reader.only(
            item.table,
            item.path,
            &["id", "heat_j", "load_w", "alert_j", "cooling"],
        );
        let key = self.key(item, "id");
        let joules = |value| Some(Energy::from_joules(value));
        let heat = self.optional(item, "heat_j", joules).unwrap_or_default();
        let load = self
            .optional(item, "load_w", Power::from_watts)
            .unwrap_or_default();
        let alert = self.optional(item, "alert_j", joules);
        let circuit = self.cooling(item, "cooling").map(|cooling| Circuit {
            heat,
            load,
            cooling,
            alert,
        });
        let id = circuit.and_then(|circuit| engine.add_circuit(circuit).ok());
        if let Some(key) = key {
            self.declare(item, &key, |builder| &mut builder.circuits, id);
        }
    }

    /// Liste de paliers. Sans `from_j`, un palier s'applique dès le circuit froid.
    fn cooling(&mut self, item: Item<'_>, name: &str) -> Option<Vec<CoolingStep>> {
        self.reader.field(item.table, item.at, item.path, name)?;
        let tables = self.reader.tables(item.table, item.path, name);
        let steps: Vec<_> = tables
            .iter()
            .filter_map(|(at, path, table)| {
                let step = Item { table, at: *at, path };
                self.reader.only(table, path, &["from_j", "power_w"]);
                let from = if table.contains_key("from_j") {
                    self.optional(step, "from_j", |value| Some(Energy::from_joules(value)))
                } else {
                    Some(Energy::default())
                };
                let power = self.reader.number(table, *at, path, "power_w", Power::from_watts);
                Some(CoolingStep {
                    from: from?,
                    power: power?,
                })
            })
            .collect();
        if steps.len() != tables.len() {
            return None;
        }
        if !is_cooling(&steps) {
            self.expected(
                item,
                name,
                "steps in order, each one cooling at least as much as the one before",
            );
            return None;
        }
        Some(steps)
    }

    fn source(&mut self, item: Item<'_>, engine: &mut Engine) {
        let Item { table, at, path } = item;
        self.reader.only(
            table,
            path,
            &["id", "seed", "shortest_seconds", "longest_seconds", "to", "lots"],
        );
        let key = self.key(item, "id");
        let seed = self.reader.number(table, at, path, "seed", Some);
        let shortest = self
            .reader
            .number(table, at, path, "shortest_seconds", SimDuration::from_secs);
        let longest = self
            .reader
            .number(table, at, path, "longest_seconds", SimDuration::from_secs);
        let to = self.find(item, "to", |builder| &builder.places);
        self.reader.field(table, at, path, "lots");
        let tables = self.reader.tables(table, path, "lots");
        let lots: Vec<_> = tables
            .iter()
            .filter_map(|(at, path, table)| self.lot(Item { table, at: *at, path }))
            .collect();
        let mut id = None;
        if let (Some(seed), Some(shortest), Some(longest), Some(to)) = (seed, shortest, longest, to)
            && lots.len() == tables.len()
        {
            let ordered = shortest.nanos() <= longest.nanos();
            // Le nom de la source sépare ses tirages de ceux des autres, à graine égale.
            let random = Random::named(seed, key.as_deref().unwrap_or_default());
            match engine.add_source(Source {
                random,
                shortest,
                longest,
                to,
                lots,
            }) {
                Ok(source) => id = Some(source),
                Err(Error::UnknownStock) => {
                    self.expected(item, "to", "an inventory that lists every resource of the lots");
                }
                Err(_) if !ordered => {
                    self.expected(item, "longest_seconds", "a delay not shorter than the shortest");
                }
                Err(_) if table.contains_key("lots") => {
                    self.expected(item, "lots", "at least one lot with a weight");
                }
                Err(_) => {}
            }
        }
        if let Some(key) = key {
            self.declare(item, &key, |builder| &mut builder.sources, id);
        }
    }

    /// Sans `lot`, les prix sont ceux d'une unité.
    fn market(&mut self, item: Item<'_>, engine: &mut Engine) {
        let Item { table, at, path } = item;
        self.reader.only(
            table,
            path,
            &[
                "id",
                "resource",
                "inventory",
                "money",
                "till",
                "lot",
                "buys",
                "sells",
            ],
        );
        let key = self.key(item, "id");
        let resource = self.named_resource(item, "resource");
        let money = self.named_resource(item, "money");
        let place = self.find(item, "inventory", |builder| &builder.places);
        let till = self.find(item, "till", |builder| &builder.places);
        let lot = if table.contains_key("lot") {
            self.reader.number(table, at, path, "lot", NonZeroU64::new)
        } else {
            Some(NonZeroU64::MIN)
        };
        let prices = self.prices(item);
        let mut id = None;
        if let (Some(resource), Some(money), Some(place), Some(till), Some(lot), Some(prices)) =
            (resource, money, place, till, lot, prices)
        {
            let stored = |place, resource| engine.stores().balance(place, resource).is_some();
            if !stored(place, resource) {
                self.expected(
                    item,
                    "inventory",
                    "an inventory that lists the resource of the market",
                );
            } else if !stored(till, money) {
                self.expected(item, "till", "an inventory that lists the money of the market");
            } else if resource == money {
                self.expected(item, "money", "another resource than the one on sale");
            } else {
                id = engine
                    .add_market(Market {
                        place,
                        resource,
                        till,
                        money,
                        lot,
                        prices,
                    })
                    .ok();
            }
        }
        if let Some(key) = key {
            self.declare(item, &key, |builder| &mut builder.markets, id);
        }
    }

    /// Barèmes `buys` et `sells`, chacun facultatif.
    fn prices(&mut self, item: Item<'_>) -> Option<Prices> {
        let (buys, sells) = (self.price_steps(item, "buys"), self.price_steps(item, "sells"));
        let prices = Prices {
            buys: buys?,
            sells: sells?,
        };
        if !prices.is_consistent() {
            let name = if item.table.contains_key("buys") {
                "buys"
            } else {
                "sells"
            };
            self.expected(
                item,
                name,
                "prices that never rise with the stock, and never pay more than the market asks",
            );
            return None;
        }
        Some(prices)
    }

    /// Sans `from`, un palier s'applique dès le stock vide.
    fn price_steps(&mut self, item: Item<'_>, name: &str) -> Option<Vec<PriceStep>> {
        let tables = self.reader.tables(item.table, item.path, name);
        let steps: Vec<_> = tables
            .iter()
            .filter_map(|(at, path, table)| {
                self.reader.only(table, path, &["from", "price"]);
                let from = if table.contains_key("from") {
                    self.reader.number(table, *at, path, "from", Some)
                } else {
                    Some(0)
                };
                let price = self.reader.number(table, *at, path, "price", Some);
                Some(PriceStep {
                    from: from?,
                    price: price?,
                })
            })
            .collect();
        (steps.len() == tables.len()).then_some(steps)
    }

    /// Une batterie avec `below_j`, ou une ressource dans un lieu avec `below`. Le champ
    /// `name` désigne le seuil lui-même.
    fn alarm(&mut self, item: Item<'_>, name: &str) -> Option<Alarm> {
        let Item { table, at, path } = item;
        let has = |name| table.contains_key(name);
        match (has("battery"), has("inventory") || has("resource")) {
            (true, false) => {
                self.reader.only(table, path, &[name, "battery", "below_j"]);
                let battery = self.find(item, "battery", |builder| &builder.batteries);
                let joules = |value| Some(Energy::from_joules(value));
                let below = self.reader.number(table, at, path, "below_j", joules);
                Some(Alarm::Battery {
                    battery: battery?,
                    below: below?,
                })
            }
            (false, true) => {
                self.reader
                    .only(table, path, &[name, "inventory", "resource", "below"]);
                let place = self.find(item, "inventory", |builder| &builder.places);
                let resource = self.resource(item);
                let below = self.reader.number(table, at, path, "below", Some);
                Some(Alarm::Stock {
                    place: place?,
                    resource: resource?,
                    below: below?,
                })
            }
            _ => {
                let expected = Problem::Expected("one battery, or one resource in one inventory");
                self.reader.report(at, path, expected);
                None
            }
        }
    }

    /// Sans `resource`, la capacité est la place commune du lieu.
    fn capacity(&mut self, item: Item<'_>) -> Option<Command> {
        let path = &join(item.path, "capacity");
        let item = self.details(item, "capacity", path)?;
        self.reader
            .only(item.table, path, &["inventory", "resource", "value"]);
        let place = self.find(item, "inventory", |builder| &builder.places);
        let capacity = self.reader.number(item.table, item.at, path, "value", Some);
        if !item.table.contains_key("resource") {
            return Some(Command::LimitSpace {
                place: place?,
                capacity: capacity?,
            });
        }
        let resource = self.resource(item);
        Some(Command::SetCapacity {
            place: place?,
            resource: resource?,
            capacity: capacity?,
        })
    }

    /// Le sujet est un marché, une machine, ou une ressource dans un lieu. Sans
    /// `delay_seconds`, l'observation est reçue aussitôt.
    fn observe(&mut self, item: Item<'_>) -> Option<Command> {
        let path = &join(item.path, "observe");
        let item = self.details(item, "observe", path)?;
        self.reader.only(
            item.table,
            path,
            &[
                "observer",
                "market",
                "machine",
                "inventory",
                "resource",
                "delay_seconds",
            ],
        );
        let observer = self.find(item, "observer", |builder| &builder.observers);
        let has = |name| item.table.contains_key(name);
        let subject = match (has("market"), has("machine"), has("inventory") || has("resource")) {
            (true, false, false) => self
                .find(item, "market", |builder| &builder.markets)
                .map(Subject::Market),
            (false, true, false) => self
                .find(item, "machine", |builder| &builder.machines)
                .map(Subject::Machine),
            (false, false, true) => {
                let place = self.find(item, "inventory", |builder| &builder.places);
                let resource = self.resource(item);
                place
                    .zip(resource)
                    .map(|(place, resource)| Subject::Stock { place, resource })
            }
            _ => {
                self.reader.report(
                    item.at,
                    path,
                    Problem::Expected("one market, one machine, or one resource in one inventory"),
                );
                None
            }
        };
        let delay = self.optional(item, "delay_seconds", |seconds| {
            if seconds == 0 {
                Some(None)
            } else {
                SimDuration::from_secs(seconds).map(Some)
            }
        });
        Some(Command::Observe {
            observer: observer?,
            subject: subject?,
            delay: delay.flatten(),
        })
    }

    /// Vente ou achat. Le lieu du client s'appelle `from` pour vendre et `to` pour acheter.
    fn trade(&mut self, item: Item<'_>, name: &str) -> Option<Command> {
        let path = &join(item.path, name);
        let item = self.details(item, name, path)?;
        let (side, place) = if name == "sell" {
            (Side::Sell, "from")
        } else {
            (Side::Buy, "to")
        };
        self.reader.only(
            item.table,
            path,
            &["market", "quantity", place, "purse", "limit", "whole"],
        );
        let market = self.find(item, "market", |builder| &builder.markets);
        let amount = self
            .reader
            .number(item.table, item.at, path, "quantity", |value| {
                (value > 0).then_some(value)
            });
        let goods = self.find(item, place, |builder| &builder.places);
        let purse = self.find(item, "purse", |builder| &builder.places);
        let limit = self.optional(item, "limit", Some);
        let whole = item.table.contains_key("whole") && self.flag(item, "whole") == Some(true);
        Some(Command::Trade(Trade {
            market: market?,
            side,
            amount: amount?,
            limit,
            goods: goods?,
            purse: purse?,
            whole,
        }))
    }

    fn lot(&mut self, item: Item<'_>) -> Option<Lot> {
        let Item { table, at, path } = item;
        self.reader
            .only(table, path, &["resource", "least", "most", "weight"]);
        let resource = self.resource(item);
        let least = self.reader.number(table, at, path, "least", Some);
        let most = self.reader.number(table, at, path, "most", Some);
        let weight = if table.contains_key("weight") {
            self.reader
                .number(table, at, path, "weight", |value| u32::try_from(value).ok())
        } else {
            Some(1)
        };
        if least.zip(most).is_some_and(|(least, most)| least > most) {
            self.expected(item, "most", "a quantity not smaller than the least");
            return None;
        }
        Some(Lot {
            resource: resource?,
            least: least?,
            most: most?,
            weight: weight?,
        })
    }

    fn machine(&mut self, item: Item<'_>, engine: &mut Engine) {
        self.reader.only(
            item.table,
            item.path,
            &[
                "id",
                "recipe",
                "from",
                "to",
                "cycles",
                "priority",
                "keep_inputs",
                "battery",
                "circuit",
                "heat_limit_j",
                "maintenance",
            ],
        );
        let key = self.key(item, "id");
        let recipe = self.recipe(item, "recipe");
        let from = self.find(item, "from", |builder| &builder.places);
        let to = self.find(item, "to", |builder| &builder.places);
        let cycles = self.optional(item, "cycles", Some);
        let priority = self
            .optional(item, "priority", |value| u32::try_from(value).ok())
            .unwrap_or(0);
        let keep = item.table.contains_key("keep_inputs") && self.flag(item, "keep_inputs") == Some(true);
        let battery = item
            .table
            .contains_key("battery")
            .then(|| self.find(item, "battery", |builder| &builder.batteries))
            .flatten();
        let limit = self.optional(item, "heat_limit_j", |value| Some(Energy::from_joules(value)));
        let link = if item.table.contains_key("circuit") {
            self.find(item, "circuit", |builder| &builder.circuits)
                .map(|circuit| HeatLink { circuit, limit })
        } else {
            if item.table.contains_key("heat_limit_j") {
                self.expected(item, "heat_limit_j", "a heat circuit for this limit");
            }
            None
        };
        let path = &join(item.path, "maintenance");
        let maintenance = self
            .details(item, "maintenance", path)
            .and_then(|care| self.maintenance(care, engine));
        let mut id = None;
        if let (Some(recipe), Some(from), Some(to)) = (recipe, from, to) {
            self.stored(item, &recipe, from, to, engine);
            let energy = |recipe: &Recipe| recipe.power.during(recipe.duration);
            let cares = maintenance
                .iter()
                .flat_map(|care| [Some(&care.recipe), care.repair.as_ref()]);
            let largest = cares.flatten().map(energy).fold(energy(&recipe), Energy::max);
            let state = battery.and_then(|battery| engine.battery(battery));
            if state.is_some_and(|state| state.capacity < largest) {
                self.expected(item, "battery", "a battery that holds the energy of a full cycle");
            }
            let machine = engine.add_machine(recipe, from, to);
            id = engine
                .set_cycles(machine, cycles)
                .and_then(|()| engine.set_priority(machine, priority))
                .and_then(|()| engine.set_keep_inputs(machine, keep))
                .and_then(|()| engine.set_battery(machine, battery))
                .and_then(|()| engine.set_circuit(machine, link))
                .and_then(|()| engine.set_maintenance(machine, maintenance))
                .is_ok()
                .then_some(machine);
        }
        if let Some(key) = key {
            self.declare(item, &key, |builder| &mut builder.machines, id);
        }
    }

    /// Sans `to`, les restes vont là où sont prises les pièces.
    fn maintenance(&mut self, item: Item<'_>, engine: &Engine) -> Option<Maintenance> {
        self.reader.only(
            item.table,
            item.path,
            &["limit", "wear", "recipe", "repair", "from", "to"],
        );
        let limit = self
            .reader
            .number(item.table, item.at, item.path, "limit", NonZeroU64::new);
        let wear = self.optional(item, "wear", Some).unwrap_or(0);
        let recipe = self.recipe(item, "recipe");
        let repair = item
            .table
            .contains_key("repair")
            .then(|| self.recipe(item, "repair"))
            .flatten();
        let from = self.find(item, "from", |builder| &builder.places);
        let to = if item.table.contains_key("to") {
            self.find(item, "to", |builder| &builder.places)
        } else {
            from
        };
        let (recipe, from, to) = (recipe?, from?, to?);
        for recipe in [Some(&recipe), repair.as_ref()].into_iter().flatten() {
            self.stored(item, recipe, from, to, engine);
        }
        Some(Maintenance {
            limit: limit?,
            wear,
            recipe,
            repair,
            from,
            to,
        })
    }

    /// Sans cette vérification, la machine resterait bloquée pour toujours.
    fn stored(
        &mut self,
        item: Item<'_>,
        recipe: &Recipe,
        from: InventoryId,
        to: InventoryId,
        engine: &Engine,
    ) {
        for (name, place, amounts) in [("from", from, &recipe.inputs), ("to", to, &recipe.outputs)] {
            let stored = |&(resource, _)| engine.stores().balance(place, resource).is_some();
            if !amounts.iter().all(stored) {
                self.expected(item, name, "an inventory that lists every resource of the recipe");
            }
        }
    }

    fn command(&mut self, item: Item<'_>, engine: &mut Engine) {
        const ACTIONS: [&str; 22] = [
            "start",
            "stop",
            "maintain",
            "recipe",
            "priority",
            "cycles",
            "keep_inputs",
            "recharge",
            "recharge_priority",
            "power_limit",
            "heat_load",
            "cooling",
            "source",
            "sell",
            "buy",
            "prices",
            "observe",
            "battery",
            "battery_capacity",
            "capacity",
            "alarm",
            "transfer",
        ];
        self.reader.only(
            item.table,
            item.path,
            &[
                "at_seconds",
                "start",
                "stop",
                "maintain",
                "recipe",
                "priority",
                "cycles",
                "keep_inputs",
                "recharge",
                "recharge_priority",
                "power_limit",
                "heat_load",
                "cooling",
                "source",
                "sell",
                "buy",
                "prices",
                "observe",
                "battery",
                "battery_capacity",
                "capacity",
                "alarm",
                "transfer",
            ],
        );
        // La date 0 est close dès le départ : la première seconde est la première date possible.
        let date = self
            .reader
            .number(item.table, item.at, item.path, "at_seconds", |seconds| {
                SimTime(0).checked_add(SimDuration::from_secs(seconds)?)
            });
        let chosen: Vec<_> = ACTIONS
            .into_iter()
            .filter(|name| item.table.contains_key(*name))
            .collect();
        let command = match chosen[..] {
            ["transfer"] => self.transfer(item),
            ["recharge"] => self.recharge(item),
            ["recharge_priority"] => {
                let path = &join(item.path, "recharge_priority");
                self.details(item, "recharge_priority", path).and_then(|item| {
                    self.reader.only(item.table, path, &["battery", "value"]);
                    let battery = self.find(item, "battery", |builder| &builder.batteries);
                    let priority = self.optional(item, "value", |value| u32::try_from(value).ok());
                    Some(Command::SetRechargePriority {
                        battery: battery?,
                        priority,
                    })
                })
            }
            ["power_limit"] => {
                let path = &join(item.path, "power_limit");
                self.details(item, "power_limit", path).map(|item| {
                    self.reader.only(item.table, path, &["power_w"]);
                    let limit = self.optional(item, "power_w", Power::from_watts);
                    Command::SetPowerLimit { limit }
                })
            }
            ["heat_load"] => {
                let path = &join(item.path, "heat_load");
                self.details(item, "heat_load", path).and_then(|item| {
                    self.reader.only(item.table, path, &["circuit", "power_w"]);
                    let circuit = self.find(item, "circuit", |builder| &builder.circuits);
                    let power = self
                        .reader
                        .number(item.table, item.at, path, "power_w", Power::from_watts);
                    Some(Command::SetHeatLoad(circuit?, power?))
                })
            }
            ["cooling"] => {
                let path = &join(item.path, "cooling");
                self.details(item, "cooling", path).and_then(|item| {
                    self.reader.only(item.table, path, &["circuit", "steps"]);
                    let circuit = self.find(item, "circuit", |builder| &builder.circuits);
                    let cooling = self.cooling(item, "steps");
                    Some(Command::SetCooling {
                        circuit: circuit?,
                        cooling: cooling?,
                    })
                })
            }
            ["source"] => {
                let path = &join(item.path, "source");
                self.details(item, "source", path).and_then(|item| {
                    self.reader.only(item.table, path, &["source", "value"]);
                    let source = self.find(item, "source", |builder| &builder.sources);
                    let enabled = self.flag(item, "value");
                    Some(Command::SetSource(source?, enabled?))
                })
            }
            [name @ ("sell" | "buy")] => self.trade(item, name),
            ["observe"] => self.observe(item),
            ["capacity"] => self.capacity(item),
            ["battery"] => {
                let path = &join(item.path, "battery");
                self.details(item, "battery", path).and_then(|item| {
                    self.reader.only(item.table, path, &["machine", "battery"]);
                    let machine = self.find(item, "machine", |builder| &builder.machines);
                    // Sans `battery`, la machine revient à l'alimentation commune.
                    let battery = if item.table.contains_key("battery") {
                        Some(self.find(item, "battery", |builder| &builder.batteries)?)
                    } else {
                        None
                    };
                    Some(Command::SetBattery {
                        machine: machine?,
                        battery,
                    })
                })
            }
            ["battery_capacity"] => {
                let path = &join(item.path, "battery_capacity");
                self.details(item, "battery_capacity", path).and_then(|item| {
                    self.reader.only(item.table, path, &["battery", "capacity_j"]);
                    let battery = self.find(item, "battery", |builder| &builder.batteries);
                    let joules = |value| Some(Energy::from_joules(value));
                    let capacity = self
                        .reader
                        .number(item.table, item.at, path, "capacity_j", joules);
                    Some(Command::SetBatteryCapacity(battery?, capacity?))
                })
            }
            ["alarm"] => {
                let path = &join(item.path, "alarm");
                self.details(item, "alarm", path).and_then(|item| {
                    let id = self.find(item, "alarm", |builder| &builder.alarms);
                    let alarm = self.alarm(item, "alarm");
                    Some(Command::SetAlarm(id?, alarm?))
                })
            }
            ["prices"] => {
                let path = &join(item.path, "prices");
                self.details(item, "prices", path).and_then(|item| {
                    self.reader.only(item.table, path, &["market", "buys", "sells"]);
                    let market = self.find(item, "market", |builder| &builder.markets);
                    let prices = self.prices(item);
                    Some(Command::SetPrices {
                        market: market?,
                        prices: prices?,
                    })
                })
            }
            ["recipe"] => self.change(item, engine),
            [name @ ("priority" | "cycles" | "keep_inputs")] => self.setting(item, name),
            ["maintain"] => {
                let machine = self.find(item, "maintain", |builder| &builder.machines);
                let machine = machine.filter(|machine| {
                    let known = engine.wear(*machine).is_some();
                    if !known {
                        self.expected(item, "maintain", "a machine with a maintenance");
                    }
                    known
                });
                machine.map(Command::Maintain)
            }
            [name] => self
                .find(item, name, |builder| &builder.machines)
                .map(|machine| Command::SetMachine(machine, name == "start")),
            _ => {
                let expected = Problem::Expected(
                    "exactly one of start, stop, maintain, recipe, priority, cycles, keep_inputs, recharge, recharge_priority, power_limit, heat_load, cooling, source, sell, buy, prices, observe, battery, battery_capacity, capacity, alarm and transfer",
                );
                self.reader.report(item.at, item.path, expected);
                None
            }
        };
        if let (Some(date), Some(command)) = (date, command)
            && engine.submit(date, command).is_err()
        {
            self.expected(item, "at_seconds", "a command that the engine accepts");
        }
    }

    /// Table qui contient les détails d'une commande.
    fn details<'t>(&mut self, item: Item<'t>, name: &str, path: &'t str) -> Option<Item<'t>> {
        let value = item.table.get(name)?;
        let at = value.span().start;
        let table = value.get_ref().as_table();
        if table.is_none() {
            self.reader.report(at, path, Problem::Expected("a table"));
        }
        Some(Item {
            table: table?,
            at,
            path,
        })
    }

    /// Réglage d'une machine. Sans `value`, le nombre de cycles devient illimité.
    fn setting(&mut self, item: Item<'_>, name: &str) -> Option<Command> {
        let path = &join(item.path, name);
        let item = self.details(item, name, path)?;
        self.reader.only(item.table, path, &["machine", "value"]);
        let machine = self.find(item, "machine", |builder| &builder.machines);
        if name == "cycles" {
            let cycles = self.optional(item, "value", Some);
            return Some(Command::SetCycles {
                machine: machine?,
                cycles,
            });
        }
        if name == "keep_inputs" {
            let keep = self.flag(item, "value");
            return Some(Command::SetKeepInputs(machine?, keep?));
        }
        let value = self.reader.number(item.table, item.at, path, "value", |value| {
            u32::try_from(value).ok()
        });
        Some(Command::SetPriority(machine?, value?))
    }

    fn change(&mut self, item: Item<'_>, engine: &Engine) -> Option<Command> {
        let path = &join(item.path, "recipe");
        let item = self.details(item, "recipe", path)?;
        self.reader
            .only(item.table, path, &["machine", "recipe", "from", "to"]);
        let machine = self.find(item, "machine", |builder| &builder.machines);
        let recipe = self.recipe(item, "recipe");
        let from = self.find(item, "from", |builder| &builder.places);
        let to = self.find(item, "to", |builder| &builder.places);
        let (recipe, from, to) = (recipe?, from?, to?);
        self.stored(item, &recipe, from, to, engine);
        Some(Command::SetRecipe {
            machine: machine?,
            recipe,
            from,
            to,
        })
    }

    fn recharge(&mut self, item: Item<'_>) -> Option<Command> {
        let path = &join(item.path, "recharge");
        let item = self.details(item, "recharge", path)?;
        self.reader.only(item.table, path, &["battery", "power_w"]);
        let battery = self.find(item, "battery", |builder| &builder.batteries);
        let power = self
            .reader
            .number(item.table, item.at, path, "power_w", Power::from_watts);
        Some(Command::SetRecharge(battery?, power?))
    }

    /// Une table, ou une liste de tables pour plusieurs transferts faits ensemble.
    fn transfer(&mut self, item: Item<'_>) -> Option<Command> {
        let count = item
            .table
            .get("transfer")?
            .get_ref()
            .as_array()
            .map(|list| list.len());
        let Some(count) = count else {
            let path = &join(item.path, "transfer");
            let item = self.details(item, "transfer", path)?;
            let (line, to) = self.goods(item)?;
            return Some(Command::Transfer(line, to));
        };
        if count == 0 {
            self.expected(item, "transfer", "at least one transfer");
        }
        let tables = self.reader.tables(item.table, item.path, "transfer");
        let moves: Vec<_> = tables
            .iter()
            .filter_map(|(at, path, table)| self.goods(Item { table, at: *at, path }))
            .collect();
        // Une ligne refusée a déjà son erreur.
        (count > 0 && moves.len() == count).then_some(Command::TransferAll(moves))
    }

    fn goods(&mut self, item: Item<'_>) -> Option<(Line, InventoryId)> {
        let Item { table, at, path } = item;
        self.reader
            .only(table, path, &["resource", "quantity", "from", "to"]);
        let resource = self.resource(item);
        let quantity = self
            .reader
            .number(table, at, path, "quantity", |value| (value > 0).then_some(value));
        let from = self.find(item, "from", |builder| &builder.places);
        let to = self.find(item, "to", |builder| &builder.places);
        if from.is_some() && from == to {
            self.expected(item, "to", "another inventory than the source");
        }
        Some((Line::new(from?, resource?, quantity?), to?))
    }

    /// Enregistre une clé, ou signale qu'elle existe déjà.
    fn declare<T: Copy>(
        &mut self,
        item: Item<'_>,
        key: &str,
        names: impl Fn(&mut Self) -> &mut BTreeMap<String, (usize, Option<T>)>,
        id: Option<T>,
    ) {
        let line = self.reader.line(item.at);
        let first = names(self).get(key).map(|(line, _)| *line);
        if let Some(line) = first {
            let file = self.reader.file().to_owned();
            self.report(item, "id", Problem::Duplicate { file, line });
        } else {
            names(self).insert(key.to_owned(), (line, id));
        }
    }

    /// Cherche l'objet cité par un champ.
    fn find<T: Copy>(
        &mut self,
        item: Item<'_>,
        name: &str,
        names: impl Fn(&Self) -> &BTreeMap<String, (usize, Option<T>)>,
    ) -> Option<T> {
        let key = self.key(item, name)?;
        let found = names(self).get(&key).map(|(_, id)| *id);
        if found.is_none() {
            self.report(item, name, Problem::NotFound(key));
        }
        found.flatten()
    }

    fn resource(&mut self, item: Item<'_>) -> Option<ResourceId> {
        self.named_resource(item, "resource")
    }

    fn named_resource(&mut self, item: Item<'_>, name: &str) -> Option<ResourceId> {
        let key = self.key(item, name)?;
        let id = self.catalog.resource_id(&key);
        if id.is_none() {
            self.report(item, name, Problem::UnknownResource(key));
        }
        id
    }

    fn recipe(&mut self, item: Item<'_>, name: &str) -> Option<Recipe> {
        let key = self.key(item, name)?;
        let recipe = self.catalog.recipe(&key).cloned();
        if recipe.is_none() {
            self.report(item, name, Problem::NotFound(key));
        }
        recipe
    }

    fn key(&mut self, item: Item<'_>, name: &str) -> Option<String> {
        self.reader
            .text(item.table, item.at, item.path, name, is_key, KEY)
    }

    fn optional<T>(&mut self, item: Item<'_>, name: &str, convert: impl Fn(u64) -> Option<T>) -> Option<T> {
        item.table.get(name)?;
        self.reader.number(item.table, item.at, item.path, name, convert)
    }

    fn flag(&mut self, item: Item<'_>, name: &str) -> Option<bool> {
        let flag = item.table.get(name).and_then(|value| value.get_ref().as_bool());
        if flag.is_none() {
            self.expected(item, name, "true or false");
        }
        flag
    }

    fn expected(&mut self, item: Item<'_>, name: &str, what: &'static str) {
        self.report(item, name, Problem::Expected(what));
    }

    /// Signale un champ, à sa position s'il est présent.
    fn report(&mut self, item: Item<'_>, name: &str, problem: Problem) {
        let at = item.table.get(name).map_or(item.at, |value| value.span().start);
        self.reader.report(at, &join(item.path, name), problem);
    }
}

fn known<T>(names: BTreeMap<String, (usize, Option<T>)>) -> BTreeMap<String, T> {
    names
        .into_iter()
        .filter_map(|(key, (_, id))| Some((key, id?)))
        .collect()
}

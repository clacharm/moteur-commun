//! Journal des demandes d'une partie, et rejeu.
//!
//! [`Recorder`] enveloppe une simulation. Il ne laisse passer que les demandes qu'il
//! sait noter : le journal est donc complet. [`Journal::replay`] refait la partie
//! depuis son départ et vérifie que chaque demande reçoit la même réponse et que
//! les événements sont les mêmes.

mod trace;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sim_content::Catalog;
use sim_engine::{
    Alarm, AlarmId, AppointmentId, Command, Engine, Error, Event, Market, MarketId, ObserverId, Sequence,
    SimDuration, SimTime, Subject,
};
use sim_industry::{Battery, BatteryId, Circuit, CircuitId, HeatLink, MachineId, Maintenance, Recipe};
use sim_persistence::Error as FileError;
use sim_resources::{InventoryId, Refusal, ResourceId};
use sim_units::Energy;
use trace::Trace;

/// Version du format des journaux. Le départ suit le format des sauvegardes.
///
/// - 3 : lieux, machines et batteries ajoutés en cours de partie, et avances sans
///   changement de date. La version 2 se lit encore.
/// - 2 : empreintes des événements. La version 1, jamais publiée, est refusée.
pub const SCHEMA_VERSION: u64 = 3;

/// Textes de ce module, un fichier par langue, pour `sim_localization`.
pub const LOCALES: &[&str] = &[
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

/// Demande faite au moteur entre deux avances. Les trois premières ont un effet à une
/// date future ; les autres, sauf [`Request::Advance`], changent le monde aussitôt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// Voir [`Engine::submit`].
    Submit {
        /// Date d'effet demandée.
        at: SimTime,
        /// Commande soumise.
        command: Command,
    },
    /// Voir [`Engine::schedule`].
    Schedule(SimTime),
    /// Voir [`Engine::cancel`].
    Cancel(AppointmentId),
    /// Avance restée à la même date, notée seulement quand elle a pu faire démarrer
    /// une machine : son ordre parmi les autres demandes compte alors.
    Advance,
    /// Voir [`Recorder::add_inventory`].
    AddInventory,
    /// Voir [`Recorder::open`].
    Open {
        /// Lieu concerné.
        inventory: InventoryId,
        /// Ressource acceptée.
        resource: ResourceId,
        /// Capacité pour cette ressource.
        capacity: u64,
        /// Stock de départ.
        initial: u64,
    },
    /// Voir [`Recorder::limit_space`].
    LimitSpace {
        /// Lieu concerné.
        inventory: InventoryId,
        /// Place commune.
        capacity: u64,
    },
    /// Voir [`Recorder::set_unit_space`].
    SetUnitSpace {
        /// Lieu concerné.
        inventory: InventoryId,
        /// Ressource concernée.
        resource: ResourceId,
        /// Place prise par une unité.
        size: u64,
    },
    /// Voir [`Recorder::set_capacity`].
    SetCapacity {
        /// Lieu concerné.
        inventory: InventoryId,
        /// Ressource concernée.
        resource: ResourceId,
        /// Nouvelle capacité.
        capacity: u64,
    },
    /// Voir [`Recorder::add_machine`].
    AddMachine {
        /// Recette de la machine.
        recipe: Recipe,
        /// Lieu où prendre les entrées.
        from: InventoryId,
        /// Lieu où ranger les sorties.
        to: InventoryId,
    },
    /// Voir [`Recorder::add_battery`].
    AddBattery(Battery),
    /// Voir [`Recorder::set_battery`].
    SetBattery {
        /// Machine concernée.
        machine: MachineId,
        /// Batterie, ou `None` : l'alimentation commune.
        battery: Option<BatteryId>,
    },
    /// Voir [`Recorder::set_recharge_priority`].
    SetRechargePriority {
        /// Batterie concernée.
        battery: BatteryId,
        /// Rang de la recharge, ou `None` : sa propre source.
        priority: Option<u32>,
    },
    /// Voir [`Recorder::set_battery_capacity`].
    SetBatteryCapacity(BatteryId, Energy),
    /// Voir [`Recorder::add_alarm`].
    AddAlarm(Alarm),
    /// Voir [`Recorder::set_alarm`].
    SetAlarm(AlarmId, Alarm),
    /// Voir [`Recorder::add_observer`].
    AddObserver,
    /// Voir [`Recorder::observe`].
    Observe {
        /// Destinataire.
        observer: ObserverId,
        /// Sujet observé.
        subject: Subject,
        /// Durée du voyage.
        delay: Option<SimDuration>,
    },
    /// Voir [`Recorder::add_market`].
    AddMarket(Market),
    /// Voir [`Recorder::add_circuit`].
    AddCircuit(Circuit),
    /// Voir [`Recorder::set_circuit`].
    SetCircuit {
        /// Machine concernée.
        machine: MachineId,
        /// Circuit et limite, ou `None` : aucun circuit.
        link: Option<HeatLink>,
    },
    /// Voir [`Recorder::set_maintenance`].
    SetMaintenance {
        /// Machine concernée.
        machine: MachineId,
        /// Entretien, ou `None` : pas d'usure.
        maintenance: Option<Maintenance>,
    },
    /// Voir [`Recorder::set_cycles`].
    SetCycles {
        /// Machine concernée.
        machine: MachineId,
        /// Nombre de cycles, ou `None` : sans fin.
        cycles: Option<u64>,
    },
    /// Voir [`Recorder::set_priority`].
    SetPriority(MachineId, u32),
    /// Voir [`Recorder::set_keep_inputs`].
    SetKeepInputs(MachineId, bool),
}

impl Request {
    /// Change le monde à la date courante, sans attendre une avance.
    fn is_immediate(&self) -> bool {
        !matches!(
            self,
            Self::Submit { .. } | Self::Schedule(_) | Self::Cancel(_) | Self::Advance
        )
    }

    fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        match self {
            Self::Submit { command, .. } => command.visit_resources(visit),
            Self::Open { resource, .. }
            | Self::SetUnitSpace { resource, .. }
            | Self::SetCapacity { resource, .. } => visit(resource),
            Self::AddAlarm(alarm) | Self::SetAlarm(_, alarm) => alarm.visit_resources(visit),
            Self::AddMachine { recipe, .. } => recipe.visit_resources(visit),
            Self::Observe { subject, .. } => subject.visit_resources(visit),
            Self::AddMarket(market) => {
                visit(&mut market.resource);
                visit(&mut market.money);
            }
            Self::SetMaintenance { maintenance, .. } => {
                if let Some(maintenance) = maintenance {
                    maintenance.visit_resources(visit);
                }
            }
            Self::Schedule(_)
            | Self::Cancel(_)
            | Self::Advance
            | Self::AddInventory
            | Self::AddObserver
            | Self::LimitSpace { .. }
            | Self::AddBattery(_)
            | Self::SetBatteryCapacity(..)
            | Self::SetBattery { .. }
            | Self::SetRechargePriority { .. }
            | Self::AddCircuit(_)
            | Self::SetCircuit { .. }
            | Self::SetCycles { .. }
            | Self::SetPriority(..)
            | Self::SetKeepInputs(..) => {}
        }
    }
}

/// Réponse immédiate du moteur. Un transfert accepté ici peut encore être refusé à
/// sa date : un événement le dit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// Commande acceptée.
    Submitted(Sequence),
    /// Rendez-vous pris.
    Scheduled(AppointmentId),
    /// Annulation : `false` si le rendez-vous était déjà passé ou annulé.
    Cancelled(bool),
    /// Demande refusée. Rien n'a changé.
    Refused(Error),
    /// Demande faite, sans autre résultat.
    Done,
    /// Lieu créé.
    InventoryAdded(InventoryId),
    /// Machine ajoutée.
    MachineAdded(MachineId),
    /// Batterie ajoutée.
    BatteryAdded(BatteryId),
    /// Circuit thermique ajouté.
    CircuitAdded(CircuitId),
    /// Seuil surveillé ajouté.
    AlarmAdded(AlarmId),
    /// Observateur ajouté.
    ObserverAdded(ObserverId),
    /// Marché ajouté.
    MarketAdded(MarketId),
    /// Demande refusée par les stocks. Rien n'a changé.
    StockRefused(Refusal),
}

/// Ligne du journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Date de la simulation quand la demande a été reçue.
    pub received: SimTime,
    /// Demande.
    pub request: Request,
    /// Réponse du moteur.
    pub answer: Answer,
}

/// Le rejeu ne suit plus l'original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Divergence {
    /// Une demande ne reçoit pas la même réponse.
    Answer {
        /// Rang de la demande dans [`Journal::entries`].
        index: usize,
        /// Date de la simulation à ce moment.
        received: SimTime,
        /// Réponse notée dans le journal.
        expected: Answer,
        /// Réponse obtenue au rejeu.
        found: Answer,
    },
    /// Les événements diffèrent entre ces deux dates, incluses.
    Events {
        /// Dernière date contrôlée sans écart, ou le départ.
        after: SimTime,
        /// Date où l'écart est constaté.
        until: SimTime,
    },
}

impl Divergence {
    /// Clé du texte à afficher à l'utilisateur, présente dans [`LOCALES`].
    pub fn key(&self) -> &'static str {
        match self {
            Self::Answer { .. } => "replay.divergence.answer",
            Self::Events { .. } => "replay.divergence.events",
        }
    }
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({self:?})", self.key())
    }
}
impl std::error::Error for Divergence {}

/// Départ d'une partie, demandes reçues et date atteinte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    start: Engine,
    entries: Vec<Entry>,
    /// Date de la dernière avance. `None` : la partie n'a pas encore avancé.
    until: Option<SimTime>,
    trace: Trace,
}

#[derive(Deserialize)]
struct Header {
    schema_version: u64,
}

/// La fin est écrite en dernier : son absence révèle un fichier tronqué.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u64,
    until: Option<SimTime>,
    /// Sauvegarde complète du départ.
    start: String,
    /// Ressources citées par les demandes.
    resources: Vec<NamedResource>,
    entries: Vec<Entry>,
    trace: Trace,
    end: End,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedResource {
    id: ResourceId,
    key: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    complete: bool,
}

impl Journal {
    /// Demandes dans l'ordre de leur réception, refus compris.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Dernière date de la partie enregistrée.
    pub fn date(&self) -> SimTime {
        self.until.unwrap_or(self.start.now())
    }

    /// Refait toute la partie et rend la simulation obtenue, en marche. Les
    /// événements sont transmis comme la première fois. Comparer ensuite avec
    /// [`Engine::same_world`].
    ///
    /// # Errors
    /// S'arrête au premier écart constaté : le départ ou les règles du moteur ont
    /// changé. Les événements sont contrôlés par groupes : quelques-uns peuvent déjà
    /// avoir été transmis.
    pub fn replay(&self, emit: impl FnMut(SimTime, Event)) -> Result<Engine, Divergence> {
        self.replay_until(self.date(), emit)
    }

    /// Refait la partie jusqu'à une date incluse, sans dépasser la fin du journal.
    /// Une date antérieure au départ rend le départ.
    ///
    /// # Errors
    /// Comme [`Journal::replay`].
    pub fn replay_until(
        &self,
        date: SimTime,
        mut emit: impl FnMut(SimTime, Event),
    ) -> Result<Engine, Divergence> {
        let mut engine = self.start.clone();
        let mut trace = Trace::default();
        // La pause et la vitesse viennent du temps réel : elles ne changent pas le monde.
        engine.resume();
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.received > date {
                break;
            }
            if entry.received > engine.now() {
                advance(&mut engine, entry.received, &mut trace, &mut emit);
                self.compare(&trace)?;
            }
            if entry.request == Request::Advance {
                advance(&mut engine, entry.received, &mut trace, &mut emit);
            }
            let found = answer(&mut engine, &entry.request);
            if found != entry.answer {
                return Err(Divergence::Answer {
                    index,
                    received: entry.received,
                    expected: entry.answer,
                    found,
                });
            }
        }
        // À la même date, seule une avance notée fait démarrer les machines : une demande
        // reçue après la dernière avance n'a encore rien déclenché.
        let target = date.min(self.date());
        if target > engine.now() {
            advance(&mut engine, target, &mut trace, &mut emit);
        }
        self.compare(&trace)?;
        if date >= self.date() && trace != self.trace {
            return Err(self.separation(trace.marks().len().min(self.trace.marks().len())));
        }
        Ok(engine)
    }

    /// Compare les groupes d'événements complets. Un groupe se ferme toujours au même
    /// événement, quel que soit le découpage des avances.
    fn compare(&self, replayed: &Trace) -> Result<(), Divergence> {
        let known = self.trace.marks();
        let differs = |&index: &usize| replayed.marks().get(index) != known.get(index);
        match (0..replayed.marks().len()).find(differs) {
            Some(index) => Err(self.separation(index)),
            None => Ok(()),
        }
    }

    /// Dates entre lesquelles se trouve l'écart du groupe `index`.
    fn separation(&self, index: usize) -> Divergence {
        let date = |index: usize| self.trace.marks().get(index).map(|mark| mark.at);
        Divergence::Events {
            after: index.checked_sub(1).and_then(date).unwrap_or(self.start.now()),
            until: date(index).unwrap_or(self.date()),
        }
    }

    /// Première date où deux parties diffèrent, par leur départ, leurs demandes ou
    /// leurs événements. `None` si elles sont identiques sur leur durée commune.
    /// [`Journal::replay_until`] permet ensuite d'examiner les deux mondes à cette date.
    ///
    /// Les deux journaux doivent être lus avec le même catalogue. Leurs événements
    /// sont gardés en mémoire pendant la comparaison.
    ///
    /// # Errors
    /// Refuse un journal que le moteur ne peut plus rejouer à l'identique.
    pub fn first_difference(&self, other: &Self) -> Result<Option<SimTime>, Divergence> {
        if !self.start.same_world(&other.start) {
            return Ok(Some(self.start.now().min(other.start.now())));
        }
        let events = |journal: &Self| {
            let mut events = Vec::new();
            journal.replay(|at, event| events.push((at, event)))?;
            Ok(events)
        };
        let end = self.date().min(other.date());
        let event = separation(&events(self)?, &events(other)?, |(at, _)| *at);
        // Une avance n'est pas une décision : ses effets se voient dans les événements.
        let requests = |journal: &Self| {
            let mut entries = journal.entries.clone();
            entries.retain(|entry| entry.request != Request::Advance);
            entries
        };
        let entry = separation(&requests(self), &requests(other), |entry| entry.received);
        Ok([event, entry].into_iter().flatten().filter(|at| *at <= end).min())
    }

    /// Transforme le journal en texte TOML, à écrire avec `sim_persistence::write_file`.
    ///
    /// # Errors
    /// Refuse une ressource utilisée mais absente du catalogue.
    pub fn save(&self, catalog: &Catalog) -> Result<String, FileError> {
        let mut used = BTreeSet::new();
        let mut entries = self.entries.clone();
        visit_resources(&mut entries, &mut |resource| {
            used.insert(*resource);
        });
        let resources = used
            .into_iter()
            .map(|id| {
                let key = &catalog.resource(id).ok_or(FileError::UnnamedResource(id))?.key;
                Ok(NamedResource { id, key: key.clone() })
            })
            .collect::<Result<_, FileError>>()?;
        toml::to_string(&Document {
            schema_version: SCHEMA_VERSION,
            until: self.until,
            start: sim_persistence::save(&self.start, catalog, "")?,
            resources,
            entries,
            trace: self.trace.clone(),
            end: End { complete: true },
        })
        .map_err(|error| FileError::Write(error.to_string()))
    }

    /// Relit un journal et vérifie sa cohérence. Le contenu des réponses n'est
    /// vérifié qu'au rejeu.
    ///
    /// # Errors
    /// Comme `sim_persistence::load`.
    pub fn load(text: &str, catalog: &Catalog) -> Result<Self, FileError> {
        let invalid = |error: toml::de::Error| FileError::Invalid(error.to_string());
        let Header { schema_version } = toml::from_str(text).map_err(invalid)?;
        if !(2..=SCHEMA_VERSION).contains(&schema_version) {
            return Err(FileError::Version(schema_version));
        }
        let document: Document = toml::from_str(text).map_err(invalid)?;
        let refuse = |reason: &str| Err(FileError::Invalid(reason.to_owned()));
        if !document.end.complete {
            return refuse("the journal is marked as incomplete");
        }
        let mut table = BTreeMap::new();
        for NamedResource { id, key } in document.resources {
            let Some(found) = catalog.resource_id(&key) else {
                return Err(FileError::UnknownResource(key));
            };
            if table.insert(id, found).is_some() {
                return refuse("a resource is listed twice");
            }
        }
        let mut entries = document.entries;
        let mut complete = true;
        visit_resources(&mut entries, &mut |resource| match table.get(resource) {
            Some(found) => *resource = *found,
            None => complete = false,
        });
        if !complete {
            return refuse("a resource is missing from the list");
        }
        let start = sim_persistence::load(&document.start, catalog)?.engine;
        // La version 2 ne notait pas une première avance restée à la date du départ.
        // Aucune de ses demandes n'agissait aussitôt : leur ordre ne compte pas.
        if schema_version == 2 && document.until == Some(start.now()) {
            entries.push(Entry {
                received: start.now(),
                request: Request::Advance,
                answer: Answer::Done,
            });
        }
        let journal = Self {
            start,
            entries,
            until: document.until,
            trace: document.trace,
        };
        if !journal.trace.is_consistent(journal.start.now(), journal.date()) {
            return refuse("the trace of the events is not consistent");
        }
        let dates = std::iter::once(journal.start.now())
            .chain(journal.entries.iter().map(|entry| entry.received))
            .chain([journal.date()]);
        if !dates.is_sorted() {
            return refuse("the dates of the journal are not in order");
        }
        Ok(journal)
    }
}

/// Simulation dont chaque demande est notée. Les événements ne le sont pas : le
/// rejeu les redonne. Le journal en garde seulement une courte empreinte, à
/// intervalles réguliers.
///
/// Un lieu, une machine ou une batterie s'ajoutent aussi en cours de partie. Préparer
/// avant les systèmes périodiques, les sources d'arrivages et l'alimentation commune.
/// Le reste change par des commandes datées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorder {
    engine: Engine,
    journal: Journal,
}

impl Recorder {
    /// Commence un journal à l'état actuel de la simulation.
    pub fn new(engine: Engine) -> Self {
        let journal = Journal {
            start: engine.clone(),
            entries: Vec::new(),
            until: None,
            trace: Trace::default(),
        };
        Self { engine, journal }
    }

    /// Reprend une partie et son journal, chacun relu de son fichier. Renvoie `None`
    /// s'ils ne s'arrêtent pas à la même date. Pour tout vérifier, comparer la
    /// simulation avec celle de [`Journal::replay`].
    pub fn continue_from(engine: Engine, journal: Journal) -> Option<Self> {
        (engine.now() == journal.date()).then_some(Self { engine, journal })
    }

    /// Lit la simulation.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Lit le journal, tenu à jour jusqu'à la date courante.
    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    /// Arrête l'enregistrement et rend la simulation et son journal.
    pub fn into_parts(self) -> (Engine, Journal) {
        (self.engine, self.journal)
    }

    /// Soumet une commande datée. Voir [`Engine::submit`].
    ///
    /// # Errors
    /// Comme [`Engine::submit`]. Le refus est noté aussi.
    pub fn submit(&mut self, at: SimTime, command: Command) -> Result<Sequence, Error> {
        let answer = self.engine.submit(at, command.clone());
        self.note(
            Request::Submit { at, command },
            answer.map_or_else(Answer::Refused, Answer::Submitted),
        );
        answer
    }

    /// Prend un rendez-vous. Voir [`Engine::schedule`].
    ///
    /// # Errors
    /// Comme [`Engine::schedule`]. Le refus est noté aussi.
    pub fn schedule(&mut self, at: SimTime) -> Result<AppointmentId, Error> {
        let answer = self.engine.schedule(at);
        self.note(
            Request::Schedule(at),
            answer.map_or_else(Answer::Refused, Answer::Scheduled),
        );
        answer
    }

    /// Annule un rendez-vous. Voir [`Engine::cancel`].
    pub fn cancel(&mut self, id: AppointmentId) -> bool {
        let cancelled = self.engine.cancel(id);
        self.note(Request::Cancel(id), Answer::Cancelled(cancelled));
        cancelled
    }

    /// Crée un lieu vide. Voir [`Stores::add_inventory`](sim_resources::Stores::add_inventory).
    ///
    /// # Errors
    /// Refuse quand tous les identifiants sont utilisés. Le refus est noté aussi.
    pub fn add_inventory(&mut self) -> Result<InventoryId, Refusal> {
        let answer = self.engine.stores_mut().add_inventory();
        self.note(
            Request::AddInventory,
            answer.map_or_else(Answer::StockRefused, Answer::InventoryAdded),
        );
        answer
    }

    /// Accepte une ressource dans un lieu, avec une capacité et un stock de départ.
    /// Voir [`Stores::open`](sim_resources::Stores::open).
    ///
    /// # Errors
    /// Comme cette fonction. Le refus est noté aussi.
    pub fn open(
        &mut self,
        inventory: InventoryId,
        resource: ResourceId,
        capacity: u64,
        initial: u64,
    ) -> Result<(), Refusal> {
        self.change_stores(Request::Open {
            inventory,
            resource,
            capacity,
            initial,
        })
    }

    /// Donne une place commune à un lieu, ou la change. Voir
    /// [`Stores::limit_space`](sim_resources::Stores::limit_space).
    ///
    /// # Errors
    /// Comme cette fonction. Le refus est noté aussi.
    pub fn limit_space(&mut self, inventory: InventoryId, capacity: u64) -> Result<(), Refusal> {
        self.change_stores(Request::LimitSpace { inventory, capacity })
    }

    /// Fixe la place prise par une unité. Voir
    /// [`Stores::set_unit_space`](sim_resources::Stores::set_unit_space).
    ///
    /// # Errors
    /// Comme cette fonction. Le refus est noté aussi.
    pub fn set_unit_space(
        &mut self,
        inventory: InventoryId,
        resource: ResourceId,
        size: u64,
    ) -> Result<(), Refusal> {
        self.change_stores(Request::SetUnitSpace {
            inventory,
            resource,
            size,
        })
    }

    /// Change aussitôt la capacité d'un stock. Voir
    /// [`Stores::set_capacity`](sim_resources::Stores::set_capacity).
    ///
    /// # Errors
    /// Comme cette fonction. Le refus est noté aussi.
    pub fn set_capacity(
        &mut self,
        inventory: InventoryId,
        resource: ResourceId,
        capacity: u64,
    ) -> Result<(), Refusal> {
        self.change_stores(Request::SetCapacity {
            inventory,
            resource,
            capacity,
        })
    }

    /// Ajoute une machine en service. Elle démarre à la prochaine avance, à la date
    /// courante : la régler avant. Voir [`Engine::add_machine`].
    pub fn add_machine(&mut self, recipe: Recipe, from: InventoryId, to: InventoryId) -> MachineId {
        let id = self.engine.add_machine(recipe.clone(), from, to);
        self.note(Request::AddMachine { recipe, from, to }, Answer::MachineAdded(id));
        id
    }

    /// Ajoute une batterie. Voir [`Engine::add_battery`].
    pub fn add_battery(&mut self, battery: Battery) -> BatteryId {
        let id = self.engine.add_battery(battery);
        self.note(Request::AddBattery(battery), Answer::BatteryAdded(id));
        id
    }

    /// Choisit la batterie d'une machine. Voir [`Engine::set_battery`].
    ///
    /// # Errors
    /// Comme [`Engine::set_battery`]. Le refus est noté aussi.
    pub fn set_battery(&mut self, machine: MachineId, battery: Option<BatteryId>) -> Result<(), Error> {
        self.change(Request::SetBattery { machine, battery })
    }

    /// Branche la recharge d'une batterie sur l'alimentation commune. Voir
    /// [`Engine::set_recharge_priority`].
    ///
    /// # Errors
    /// Comme [`Engine::set_recharge_priority`]. Le refus est noté aussi.
    pub fn set_recharge_priority(&mut self, battery: BatteryId, priority: Option<u32>) -> Result<(), Error> {
        self.change(Request::SetRechargePriority { battery, priority })
    }

    /// Change aussitôt la capacité d'une batterie. Voir [`Engine::set_battery_capacity`].
    ///
    /// # Errors
    /// Comme [`Engine::set_battery_capacity`]. Le refus est noté aussi.
    pub fn set_battery_capacity(&mut self, battery: BatteryId, capacity: Energy) -> Result<(), Error> {
        self.change(Request::SetBatteryCapacity(battery, capacity))
    }

    /// Surveille un stock ou une batterie. Voir [`Engine::add_alarm`].
    ///
    /// # Errors
    /// Comme [`Engine::add_alarm`]. Le refus est noté aussi.
    pub fn add_alarm(&mut self, alarm: Alarm) -> Result<AlarmId, Error> {
        let answer = self.engine.add_alarm(alarm);
        self.note(
            Request::AddAlarm(alarm),
            answer.map_or_else(Answer::Refused, Answer::AlarmAdded),
        );
        answer
    }

    /// Remplace aussitôt un seuil. Voir [`Engine::set_alarm`].
    ///
    /// # Errors
    /// Comme [`Engine::set_alarm`]. Le refus est noté aussi.
    pub fn set_alarm(&mut self, id: AlarmId, alarm: Alarm) -> Result<(), Error> {
        self.change(Request::SetAlarm(id, alarm))
    }

    /// Ajoute un observateur. Voir [`Engine::add_observer`].
    pub fn add_observer(&mut self) -> ObserverId {
        let id = self.engine.add_observer();
        self.note(Request::AddObserver, Answer::ObserverAdded(id));
        id
    }

    /// Observe un sujet à la date courante. Voir [`Engine::observe`].
    ///
    /// # Errors
    /// Comme [`Engine::observe`]. Le refus est noté aussi.
    pub fn observe(
        &mut self,
        observer: ObserverId,
        subject: Subject,
        delay: Option<SimDuration>,
    ) -> Result<(), Error> {
        let answer = self.engine.observe(observer, subject, delay);
        let request = Request::Observe {
            observer,
            subject,
            delay,
        };
        self.note(request, answer.map_or_else(Answer::Refused, |()| Answer::Done));
        answer
    }

    /// Ajoute un marché. Voir [`Engine::add_market`].
    ///
    /// # Errors
    /// Comme [`Engine::add_market`]. Le refus est noté aussi.
    pub fn add_market(&mut self, market: Market) -> Result<MarketId, Error> {
        let answer = self.engine.add_market(market.clone());
        self.note(
            Request::AddMarket(market),
            answer.map_or_else(Answer::Refused, Answer::MarketAdded),
        );
        answer
    }

    /// Ajoute un circuit thermique. Voir [`Engine::add_circuit`].
    ///
    /// # Errors
    /// Comme [`Engine::add_circuit`]. Le refus est noté aussi.
    pub fn add_circuit(&mut self, circuit: Circuit) -> Result<CircuitId, Error> {
        let answer = self.engine.add_circuit(circuit.clone());
        self.note(
            Request::AddCircuit(circuit),
            answer.map_or_else(Answer::Refused, Answer::CircuitAdded),
        );
        answer
    }

    /// Relie une machine à un circuit thermique. Voir [`Engine::set_circuit`].
    ///
    /// # Errors
    /// Comme [`Engine::set_circuit`]. Le refus est noté aussi.
    pub fn set_circuit(&mut self, machine: MachineId, link: Option<HeatLink>) -> Result<(), Error> {
        self.change(Request::SetCircuit { machine, link })
    }

    /// Fixe l'entretien d'une machine. Voir [`Engine::set_maintenance`].
    ///
    /// # Errors
    /// Comme [`Engine::set_maintenance`]. Le refus est noté aussi.
    pub fn set_maintenance(
        &mut self,
        machine: MachineId,
        maintenance: Option<Maintenance>,
    ) -> Result<(), Error> {
        self.change(Request::SetMaintenance { machine, maintenance })
    }

    /// Fixe aussitôt le nombre de cycles encore à commencer. Zéro : une machine neuve
    /// attend, à l'arrêt. Voir [`Engine::set_cycles`].
    ///
    /// # Errors
    /// Comme [`Engine::set_cycles`]. Le refus est noté aussi.
    pub fn set_cycles(&mut self, machine: MachineId, cycles: Option<u64>) -> Result<(), Error> {
        self.change(Request::SetCycles { machine, cycles })
    }

    /// Fixe aussitôt le rang de départ d'une machine. Voir [`Engine::set_priority`].
    ///
    /// # Errors
    /// Comme [`Engine::set_priority`]. Le refus est noté aussi.
    pub fn set_priority(&mut self, machine: MachineId, priority: u32) -> Result<(), Error> {
        self.change(Request::SetPriority(machine, priority))
    }

    /// Choisit aussitôt si une machine bloquée garde ses entrées. Voir
    /// [`Engine::set_keep_inputs`].
    ///
    /// # Errors
    /// Comme [`Engine::set_keep_inputs`]. Le refus est noté aussi.
    pub fn set_keep_inputs(&mut self, machine: MachineId, keep: bool) -> Result<(), Error> {
        self.change(Request::SetKeepInputs(machine, keep))
    }

    /// Demande sans autre résultat qu'un refus du moteur.
    fn change(&mut self, request: Request) -> Result<(), Error> {
        let answer = answer(&mut self.engine, &request);
        self.note(request, answer);
        match answer {
            Answer::Refused(error) => Err(error),
            _ => Ok(()),
        }
    }

    /// Demande sans autre résultat qu'un refus des stocks.
    fn change_stores(&mut self, request: Request) -> Result<(), Refusal> {
        let answer = answer(&mut self.engine, &request);
        self.note(request, answer);
        match answer {
            Answer::StockRefused(refusal) => Err(refusal),
            _ => Ok(()),
        }
    }

    fn note(&mut self, request: Request, answer: Answer) {
        self.journal.entries.push(Entry {
            received: self.engine.now(),
            request,
            answer,
        });
    }

    /// Met en pause. Voir [`Engine::pause`]. N'est pas noté.
    pub fn pause(&mut self) {
        self.engine.pause();
    }

    /// Quitte la pause. Voir [`Engine::resume`]. N'est pas noté.
    pub fn resume(&mut self) {
        self.engine.resume();
    }

    /// Change la vitesse. Voir [`Engine::set_speed`]. N'est pas noté.
    pub fn set_speed(&mut self, numerator: NonZeroU32, denominator: NonZeroU32) {
        self.engine.set_speed(numerator, denominator);
    }

    /// Avance d'un pas en pause. Voir [`Engine::step`].
    ///
    /// # Errors
    /// Comme [`Engine::step`].
    pub fn step(&mut self, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        self.engine.step(self.journal.trace.watch(emit))?;
        self.journal.until = Some(self.engine.now());
        Ok(())
    }

    /// Avance selon le temps réel. Voir [`Engine::drive`].
    ///
    /// # Errors
    /// Comme [`Engine::drive`].
    pub fn drive(&mut self, elapsed: Duration, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        let from = self.engine.now();
        self.engine.drive(elapsed, self.journal.trace.watch(emit))?;
        self.advanced(from);
        Ok(())
    }

    /// Avance jusqu'à une date. Voir [`Engine::run_until`].
    ///
    /// # Errors
    /// Comme [`Engine::run_until`].
    pub fn run_until(&mut self, target: SimTime, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        let from = self.engine.now();
        self.engine.run_until(target, self.journal.trace.watch(emit))?;
        self.advanced(from);
        Ok(())
    }

    /// En pause, ces avances n'ont rien fait.
    fn advanced(&mut self, from: SimTime) {
        if self.engine.is_paused() {
            return;
        }
        let now = self.engine.now();
        if now == from && self.may_start_machines() {
            self.note(Request::Advance, Answer::Done);
        }
        self.journal.until = Some(now);
    }

    /// Depuis la dernière avance, le monde a pu changer à la date courante.
    fn may_start_machines(&self) -> bool {
        let now = self.engine.now();
        let mut recent = self
            .journal
            .entries
            .iter()
            .rev()
            .take_while(|entry| entry.received == now && entry.request != Request::Advance);
        self.journal.until.is_none() || recent.any(|entry| entry.request.is_immediate())
    }
}

fn answer(engine: &mut Engine, request: &Request) -> Answer {
    match request {
        Request::Submit { at, command } => engine
            .submit(*at, command.clone())
            .map_or_else(Answer::Refused, Answer::Submitted),
        Request::Schedule(at) => engine
            .schedule(*at)
            .map_or_else(Answer::Refused, Answer::Scheduled),
        Request::Cancel(id) => Answer::Cancelled(engine.cancel(*id)),
        // Le rejeu avance lui-même, car il transmet les événements.
        Request::Advance => Answer::Done,
        Request::AddInventory => engine
            .stores_mut()
            .add_inventory()
            .map_or_else(Answer::StockRefused, Answer::InventoryAdded),
        Request::Open {
            inventory,
            resource,
            capacity,
            initial,
        } => done(
            engine
                .stores_mut()
                .open(*inventory, *resource, *capacity, *initial),
            Answer::StockRefused,
        ),
        Request::LimitSpace { inventory, capacity } => done(
            engine.stores_mut().limit_space(*inventory, *capacity),
            Answer::StockRefused,
        ),
        Request::SetUnitSpace {
            inventory,
            resource,
            size,
        } => done(
            engine.stores_mut().set_unit_space(*inventory, *resource, *size),
            Answer::StockRefused,
        ),
        Request::SetCapacity {
            inventory,
            resource,
            capacity,
        } => done(
            engine.stores_mut().set_capacity(*inventory, *resource, *capacity),
            Answer::StockRefused,
        ),
        Request::AddMachine { recipe, from, to } => {
            Answer::MachineAdded(engine.add_machine(recipe.clone(), *from, *to))
        }
        Request::AddBattery(battery) => Answer::BatteryAdded(engine.add_battery(*battery)),
        Request::SetBattery { machine, battery } => {
            done(engine.set_battery(*machine, *battery), Answer::Refused)
        }
        Request::SetRechargePriority { battery, priority } => {
            done(engine.set_recharge_priority(*battery, *priority), Answer::Refused)
        }
        Request::SetBatteryCapacity(battery, capacity) => {
            done(engine.set_battery_capacity(*battery, *capacity), Answer::Refused)
        }
        Request::AddAlarm(alarm) => engine
            .add_alarm(*alarm)
            .map_or_else(Answer::Refused, Answer::AlarmAdded),
        Request::SetAlarm(id, alarm) => done(engine.set_alarm(*id, *alarm), Answer::Refused),
        Request::AddObserver => Answer::ObserverAdded(engine.add_observer()),
        Request::Observe {
            observer,
            subject,
            delay,
        } => engine
            .observe(*observer, *subject, *delay)
            .map_or_else(Answer::Refused, |()| Answer::Done),
        Request::AddMarket(market) => engine
            .add_market(market.clone())
            .map_or_else(Answer::Refused, Answer::MarketAdded),
        Request::AddCircuit(circuit) => engine
            .add_circuit(circuit.clone())
            .map_or_else(Answer::Refused, Answer::CircuitAdded),
        Request::SetCircuit { machine, link } => done(engine.set_circuit(*machine, *link), Answer::Refused),
        Request::SetMaintenance { machine, maintenance } => done(
            engine.set_maintenance(*machine, maintenance.clone()),
            Answer::Refused,
        ),
        Request::SetCycles { machine, cycles } => done(engine.set_cycles(*machine, *cycles), Answer::Refused),
        Request::SetPriority(id, priority) => done(engine.set_priority(*id, *priority), Answer::Refused),
        Request::SetKeepInputs(id, keep) => done(engine.set_keep_inputs(*id, *keep), Answer::Refused),
    }
}

fn done<E>(result: Result<(), E>, refused: impl FnOnce(E) -> Answer) -> Answer {
    result.map_or_else(refused, |()| Answer::Done)
}

/// La cible ne précède jamais l'horloge : les dates d'un journal sont croissantes.
fn advance(engine: &mut Engine, target: SimTime, trace: &mut Trace, emit: &mut impl FnMut(SimTime, Event)) {
    let advanced = engine.run_until(target, trace.watch(emit));
    debug_assert!(advanced.is_ok(), "{advanced:?}");
}

/// Date du premier élément différent, ou du premier en trop.
fn separation<T: PartialEq>(left: &[T], right: &[T], date: impl Fn(&T) -> SimTime) -> Option<SimTime> {
    let same = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    [left.get(same), right.get(same)]
        .into_iter()
        .flatten()
        .map(date)
        .min()
}

fn visit_resources(entries: &mut [Entry], visit: &mut dyn FnMut(&mut ResourceId)) {
    for entry in entries {
        entry.request.visit_resources(visit);
        if let Answer::StockRefused(refusal) = &mut entry.answer {
            refusal.visit_resources(visit);
        }
    }
}

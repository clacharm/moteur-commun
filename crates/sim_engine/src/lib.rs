//! Pilotage déterministe d'un monde : horloge, stocks et machines.
//!
//! ```
//! use sim_engine::{Engine, SimDuration, SimTime, SystemId};
//! let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
//! engine.register(SystemId(7), SimDuration::from_secs(10).unwrap()).unwrap();
//! let mut count = 0;
//! engine.run_until(SimTime(300_000_000_000), |_, _| count += 1).unwrap();
//! assert_eq!(count, 30);
//! ```

mod gauge;
mod knowledge;
mod market;
mod source;

use gauge::Alarms;
pub use gauge::{Alarm, AlarmId, AlarmState, StockGauge};
use knowledge::Knowledge;
pub use knowledge::{Facts, Observation, ObserverId, Subject};
use market::Markets;
pub use market::{Market, MarketId, MarketView, PriceStep, Prices, Quote, Shortfall, Side, Trade};
use serde::{Deserialize, Serialize};
use sim_core::{Key, Phase, Scheduler};
pub use sim_core::{Random, Sequence, SimDuration, SimTime};
use sim_industry::{
    Battery, BatteryId, BatteryState, Blocked, Change, Circuit, CircuitId, CircuitState, CoolingStep,
    Factory, HeatLink, MachineId, Maintenance, Recipe, Status, Wear, is_cooling,
};
use sim_resources::{InventoryId, Line, Refusal, ResourceId, Stores};
use sim_units::{Energy, Power};
use source::Sources;
pub use source::{Lot, Source, SourceId, SourceState};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

/// Identifiant stable fourni par le scénario.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SystemId(pub u64);

/// Rendez-vous unique. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AppointmentId(u64);

impl AppointmentId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Demande appliquée avant les calculs périodiques de la même date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// Active ou suspend les appels sans décaler leur calendrier.
    SetEnabled(SystemId, bool),
    /// Met en service ou arrête une machine. Le cycle en cours se termine.
    SetMachine(MachineId, bool),
    /// Fixe le rang de départ d'une machine, le plus petit d'abord. Le cycle en
    /// cours se termine.
    SetPriority(MachineId, u32),
    /// Choisit si une machine bloquée garde les entrées déjà libres qu'elle
    /// consommera.
    SetKeepInputs(MachineId, bool),
    /// Fixe le nombre de cycles encore à commencer. Le cycle en cours se termine.
    SetCycles {
        /// Machine concernée.
        machine: MachineId,
        /// Nombre de cycles, ou `None` : sans fin.
        cycles: Option<u64>,
    },
    /// Choisit la source des prochains cycles d'une machine.
    SetBattery {
        /// Machine concernée.
        machine: MachineId,
        /// Batterie, ou `None` : l'alimentation commune.
        battery: Option<BatteryId>,
    },
    /// Change la capacité d'une batterie. Voir [`Engine::set_battery_capacity`].
    SetBatteryCapacity(BatteryId, Energy),
    /// Change la capacité d'un stock, ou répond [`Event::Refused`] si elle est trop
    /// petite à cette date. Voir [`Stores::set_capacity`].
    SetCapacity {
        /// Lieu concerné.
        place: InventoryId,
        /// Ressource concernée.
        resource: ResourceId,
        /// Nouvelle capacité.
        capacity: u64,
    },
    /// Change la place commune d'un lieu, ou répond [`Event::Refused`] si elle est trop
    /// petite à cette date. Voir [`Stores::limit_space`].
    LimitSpace {
        /// Lieu concerné.
        place: InventoryId,
        /// Nouvelle place commune.
        capacity: u64,
    },
    /// Remplace un seuil surveillé, par exemple après un changement de capacité.
    SetAlarm(AlarmId, Alarm),
    /// Fixe la puissance de recharge d'une batterie. Nulle : la batterie est débranchée.
    SetRecharge(BatteryId, Power),
    /// Branche la recharge d'une batterie sur l'alimentation commune, ou l'en retire.
    SetRechargePriority {
        /// Batterie concernée.
        battery: BatteryId,
        /// Rang de la recharge, ou `None` : sa propre source.
        priority: Option<u32>,
    },
    /// Fixe la puissance commune, par exemple après une panne. Les cycles en cours se
    /// terminent ; les recharges communes diminuent aussitôt.
    SetPowerLimit {
        /// Puissance disponible, ou `None` : sans limite.
        limit: Option<Power>,
    },
    /// Fixe la chaleur versée dans un circuit par autre chose que les machines.
    SetHeatLoad(CircuitId, Power),
    /// Remplace les paliers de refroidissement d'un circuit, par exemple après une panne.
    SetCooling {
        /// Circuit concerné.
        circuit: CircuitId,
        /// Nouveaux paliers. Voir [`Circuit::cooling`].
        cooling: Vec<CoolingStep>,
    },
    /// Change la recette et les lieux d'une machine. Le cycle en cours se termine.
    SetRecipe {
        /// Machine concernée.
        machine: MachineId,
        /// Recette des prochains cycles.
        recipe: Recipe,
        /// Lieu où prendre les entrées.
        from: InventoryId,
        /// Lieu où ranger les sorties.
        to: InventoryId,
    },
    /// Demande l'entretien d'une machine, après son cycle en cours.
    Maintain(MachineId),
    /// Arrête ou relance une source d'arrivages, sans changer son calendrier ni ses
    /// tirages : ce qui devait arriver pendant l'arrêt est annulé.
    SetSource(SourceId, bool),
    /// Vend à un marché ou lui achète, au prix de cette date. L'échange peut être partiel.
    Trade(Trade),
    /// Remplace les barèmes d'un marché.
    SetPrices {
        /// Marché concerné.
        market: MarketId,
        /// Nouveaux barèmes.
        prices: Prices,
    },
    /// Photographie un sujet et envoie le résultat à un observateur.
    Observe {
        /// Destinataire.
        observer: ObserverId,
        /// Sujet observé.
        subject: Subject,
        /// Durée du voyage. `None` : reçue aussitôt. Un message qui arriverait après la
        /// dernière date représentable est perdu.
        delay: Option<SimDuration>,
    },
    /// Déplace une quantité libre vers un autre lieu.
    Transfer(Line, InventoryId),
    /// Fait plusieurs transferts dans l'ordre donné, tous ou aucun. Voir
    /// [`Stores::transfer_all`]. Un seul événement répond pour l'ensemble.
    TransferAll(Vec<(Line, InventoryId)>),
}

impl Command {
    /// Présente chaque ressource citée, pour la lire ou la renuméroter.
    pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        match self {
            Self::Transfer(line, _) => visit(&mut line.resource),
            Self::SetCapacity { resource, .. } => visit(resource),
            Self::SetAlarm(_, alarm) => alarm.visit_resources(visit),
            Self::SetRecipe { recipe, .. } => recipe.visit_resources(visit),
            Self::Observe { subject, .. } => subject.visit_resources(visit),
            Self::TransferAll(moves) => {
                for (line, _) in moves {
                    visit(&mut line.resource);
                }
            }
            Self::SetEnabled(..)
            | Self::SetMachine(..)
            | Self::SetPriority(..)
            | Self::SetKeepInputs(..)
            | Self::SetBattery { .. }
            | Self::SetBatteryCapacity(..)
            | Self::LimitSpace { .. }
            | Self::SetRecharge(..)
            | Self::SetRechargePriority { .. }
            | Self::SetPowerLimit { .. }
            | Self::Trade(_)
            | Self::SetPrices { .. }
            | Self::SetHeatLoad(..)
            | Self::SetCooling { .. }
            | Self::Maintain(_)
            | Self::SetSource(..)
            | Self::SetCycles { .. } => {}
        }
    }
}

/// Fait émis à une date simulée.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Event {
    /// L'état d'activation a changé.
    EnabledChanged(SystemId, bool),
    /// Échéance d'un système actif.
    Tick(SystemId),
    /// Aucune séquence disponible pour le prochain rendez-vous.
    ScheduleExhausted(SystemId),
    /// Un rendez-vous unique est arrivé.
    Due(AppointmentId),
    /// Une machine commence un cycle.
    Started(MachineId),
    /// Une machine a terminé un cycle : ses produits sont en stock.
    Finished(MachineId),
    /// L'entretien d'une machine commence.
    MaintenanceStarted(MachineId),
    /// L'entretien d'une machine est terminé : son usure est nulle.
    MaintenanceFinished(MachineId),
    /// Une machine ne peut pas commencer. Émis une fois par cause.
    Blocked(MachineId, Blocked),
    /// Une machine est mise en service ou arrêtée.
    MachineChanged(MachineId, bool),
    /// Le rang de départ d'une machine a changé.
    PriorityChanged(MachineId, u32),
    /// Une machine garde désormais ses entrées quand elle est bloquée, ou ne les garde plus.
    KeepInputsChanged(MachineId, bool),
    /// Le nombre de cycles encore à commencer a été fixé.
    CyclesChanged(MachineId, Option<u64>),
    /// La recette d'une machine a changé, pour ses prochains cycles.
    RecipeChanged(MachineId),
    /// La source des prochains cycles d'une machine a été choisie.
    BatteryChanged(MachineId, Option<BatteryId>),
    /// La capacité d'une batterie a changé. Elle peut dépasser la demande : elle contient
    /// au moins l'énergie promise aux cycles en cours.
    BatteryCapacityChanged(BatteryId, Energy),
    /// La capacité d'un stock a été fixée.
    CapacityChanged {
        /// Lieu concerné.
        place: InventoryId,
        /// Ressource concernée.
        resource: ResourceId,
        /// Nouvelle capacité.
        capacity: u64,
    },
    /// La place commune d'un lieu a été fixée.
    SpaceChanged(InventoryId, u64),
    /// Un niveau surveillé passe sous son seuil (`true`), ou le rejoint (`false`).
    /// Dernier signal d'une date, après les départs de cycle.
    LevelLow(AlarmId, bool),
    /// Un seuil surveillé a été remplacé.
    AlarmChanged(AlarmId),
    /// La puissance de recharge d'une batterie a changé.
    RechargeChanged(BatteryId, Power),
    /// La recharge d'une batterie a changé de rang ou de source.
    RechargePriorityChanged(BatteryId, Option<u32>),
    /// La puissance commune a changé.
    PowerLimitChanged(Option<Power>),
    /// La chaleur d'un circuit dépasse son seuil d'alerte.
    Overheated(CircuitId),
    /// La chaleur d'un circuit ne dépasse plus son seuil d'alerte.
    Cooled(CircuitId),
    /// La chaleur versée par autre chose que les machines a changé.
    HeatLoadChanged(CircuitId, Power),
    /// Les paliers de refroidissement d'un circuit ont changé.
    CoolingChanged(CircuitId),
    /// Un arrivage a été livré. Ce qui ne tenait pas est perdu.
    Arrived {
        /// Source de l'arrivage.
        source: SourceId,
        /// Ressource livrée.
        resource: ResourceId,
        /// Quantité entrée en stock.
        delivered: u64,
        /// Quantité perdue, faute de place.
        lost: u64,
    },
    /// Une source d'arrivages est relancée ou arrêtée.
    SourceChanged(SourceId, bool),
    /// Réponse à une demande d'échange, même si rien n'a pu être échangé.
    Traded(Sequence, Quote),
    /// Les barèmes d'un marché ont changé.
    PricesChanged(MarketId),
    /// Un observateur a reçu une observation.
    Observed {
        /// Contenu, avec ses dates d'émission et de réception.
        observation: Observation,
        /// `false` si une observation plus récente du même sujet était déjà reçue.
        latest: bool,
    },
    /// Un transfert demandé a été fait.
    Transferred(Sequence),
    /// Un transfert ou une capacité demandés étaient impossibles à leur date. Rien n'a changé.
    Refused(Sequence, Refusal),
}

impl From<Change> for Event {
    fn from(change: Change) -> Self {
        match change {
            Change::Started(id) => Self::Started(id),
            Change::Finished(id) => Self::Finished(id),
            Change::MaintenanceStarted(id) => Self::MaintenanceStarted(id),
            Change::MaintenanceFinished(id) => Self::MaintenanceFinished(id),
            Change::Blocked(id, cause) => Self::Blocked(id, cause),
            Change::Overheated(id) => Self::Overheated(id),
            Change::Cooled(id) => Self::Cooled(id),
        }
    }
}

/// Fichiers de langue du moteur, à joindre à ceux de l’application.
pub const LOCALES: &[&str] = &[
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

/// Erreur de configuration, de commande ou de pilotage.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Error {
    /// Une date clôturée ne peut plus recevoir de demande.
    ClosedTime,
    /// La cible précède l'horloge.
    PastTarget,
    /// Cet identifiant existe déjà.
    DuplicateSystem,
    /// Le système demandé est absent.
    UnknownSystem,
    /// La machine demandée est absente.
    UnknownMachine,
    /// La batterie demandée est absente.
    UnknownBattery,
    /// Le circuit thermique demandé est absent.
    UnknownCircuit,
    /// Les paliers de refroidissement ne sont pas dans l'ordre.
    InvalidCooling,
    /// Cette machine n'a pas d'entretien.
    NoMaintenance,
    /// Un entretien est en cours.
    MaintenanceRunning,
    /// La source demandée est absente.
    UnknownSource,
    /// Une source a besoin d'un délai et de quantités dans l'ordre, et d'au moins un
    /// lot de poids non nul.
    InvalidSource,
    /// Le marché demandé est absent.
    UnknownMarket,
    /// Les barèmes ne sont pas dans l'ordre, permettent un gain sans risque, ou la
    /// marchandise est aussi la monnaie.
    InvalidMarket,
    /// L'observateur demandé est absent.
    UnknownObserver,
    /// Le client et le marché ont un lieu en commun.
    InvalidTrade,
    /// Le lieu n'existe pas ou n'accepte pas une des ressources.
    UnknownStock,
    /// Aucun seuil surveillé ne porte cet identifiant.
    UnknownAlarm,
    /// La date dépasse l'horizon.
    TimeOverflow,
    /// Tous les numéros de l'agenda sont utilisés.
    SequenceExhausted,
    /// Le pas manuel exige une pause.
    Running,
}

impl Error {
    /// Clé du texte à afficher à l’utilisateur, présente dans [`LOCALES`].
    pub fn key(self) -> &'static str {
        match self {
            Self::ClosedTime => "engine.error.closed_time",
            Self::PastTarget => "engine.error.past_target",
            Self::DuplicateSystem => "engine.error.duplicate_system",
            Self::UnknownSystem => "engine.error.unknown_system",
            Self::UnknownMachine => "engine.error.unknown_machine",
            Self::UnknownBattery => "engine.error.unknown_battery",
            Self::UnknownCircuit => "engine.error.unknown_circuit",
            Self::InvalidCooling => "engine.error.invalid_cooling",
            Self::NoMaintenance => "engine.error.no_maintenance",
            Self::MaintenanceRunning => "engine.error.maintenance_running",
            Self::UnknownSource => "engine.error.unknown_source",
            Self::InvalidSource => "engine.error.invalid_source",
            Self::UnknownMarket => "engine.error.unknown_market",
            Self::InvalidMarket => "engine.error.invalid_market",
            Self::InvalidTrade => "engine.error.invalid_trade",
            Self::UnknownObserver => "engine.error.unknown_observer",
            Self::UnknownStock => "engine.error.unknown_stock",
            Self::UnknownAlarm => "engine.error.unknown_alarm",
            Self::TimeOverflow => "engine.error.time_overflow",
            Self::SequenceExhausted => "engine.error.sequence_exhausted",
            Self::Running => "engine.error.running",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ClosedTime => "date déjà clôturée",
            Self::PastTarget => "cible antérieure au temps simulé",
            Self::DuplicateSystem => "système déjà enregistré",
            Self::UnknownSystem => "système inconnu",
            Self::UnknownMachine => "machine inconnue",
            Self::UnknownBattery => "batterie inconnue",
            Self::UnknownCircuit => "circuit thermique inconnu",
            Self::InvalidCooling => "paliers de refroidissement mal ordonnés",
            Self::NoMaintenance => "cette machine n’a pas d’entretien",
            Self::MaintenanceRunning => "entretien en cours",
            Self::UnknownSource => "source d’arrivages inconnue",
            Self::InvalidSource => "source d’arrivages mal décrite",
            Self::UnknownMarket => "marché inconnu",
            Self::InvalidMarket => "marché mal décrit",
            Self::UnknownObserver => "observateur inconnu",
            Self::InvalidTrade => "le client et le marché ont un lieu en commun",
            Self::UnknownStock => "ce lieu n’accepte pas cette ressource",
            Self::UnknownAlarm => "seuil surveillé inconnu",
            Self::TimeOverflow => "horizon temporel dépassé",
            Self::SequenceExhausted => "séquences épuisées",
            Self::Running => "mettre en pause avant le pas manuel",
        })
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Action {
    Apply(Command),
    Update(SystemId),
    Meet(AppointmentId),
}

impl Action {
    /// Étape et identifiant qui fixent sa place à une date.
    fn rank(&self) -> (Phase, u64) {
        match self {
            Self::Apply(_) => (Phase::Command, 0),
            Self::Update(id) => (Phase::System, id.0),
            Self::Meet(id) => (Phase::Completion, id.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct System {
    period: SimDuration,
    enabled: bool,
}

/// Forme enregistrée d'une simulation, toujours prise après une date clôturée.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineImage {
    now: SimTime,
    step_size: SimDuration,
    paused: bool,
    numerator: NonZeroU32,
    denominator: NonZeroU32,
    remainder: u64,
    changed: bool,
    next_sequence: u64,
    next_appointment: u64,
    appointments: BTreeSet<AppointmentId>,
    systems: Vec<SystemImage>,
    agenda: Vec<EntryImage>,
    // Absentes des sauvegardes de version 1 à 8.
    #[serde(default)]
    sources: Sources,
    // Absents des sauvegardes de version 1 à 11.
    #[serde(default)]
    markets: Markets,
    // Absentes des sauvegardes de version 1 à 12.
    #[serde(default, skip_serializing_if = "Knowledge::is_empty")]
    knowledge: Knowledge,
    // Absents des sauvegardes de version 1 à 13.
    #[serde(default, skip_serializing_if = "Alarms::is_empty")]
    alarms: Alarms,
    stores: Stores,
    factory: Factory,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SystemImage {
    id: SystemId,
    period: SimDuration,
    enabled: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryImage {
    at: SimTime,
    sequence: Sequence,
    action: Action,
}

impl From<Engine> for EngineImage {
    fn from(engine: Engine) -> Self {
        Self {
            now: engine.now,
            step_size: engine.step_size,
            paused: engine.paused,
            numerator: engine.numerator,
            denominator: engine.denominator,
            remainder: engine.remainder,
            changed: engine.changed,
            next_sequence: engine.agenda.next_sequence(),
            next_appointment: engine.next_appointment,
            appointments: engine.appointments,
            systems: engine
                .systems
                .into_iter()
                .map(|(id, System { period, enabled })| SystemImage { id, period, enabled })
                .collect(),
            agenda: engine
                .agenda
                .entries()
                .map(|(key, action)| EntryImage {
                    at: key.at,
                    sequence: key.sequence,
                    action: action.clone(),
                })
                .collect(),
            sources: engine.sources,
            markets: engine.markets,
            knowledge: engine.knowledge,
            alarms: engine.alarms,
            stores: engine.stores,
            factory: engine.factory,
        }
    }
}

impl TryFrom<EngineImage> for Engine {
    type Error = &'static str;

    fn try_from(image: EngineImage) -> Result<Self, &'static str> {
        let entries = image
            .agenda
            .into_iter()
            .map(|EntryImage { at, sequence, action }| {
                let (phase, id) = action.rank();
                let key = Key {
                    at,
                    phase,
                    priority: 0,
                    id,
                    sequence,
                };
                (key, action)
            });
        let mut systems = BTreeMap::new();
        for SystemImage { id, period, enabled } in image.systems {
            if systems.insert(id, System { period, enabled }).is_some() {
                return Err("two systems have the same identifier");
            }
        }
        let engine = Self {
            now: image.now,
            step_size: image.step_size,
            paused: image.paused,
            numerator: image.numerator,
            denominator: image.denominator,
            remainder: image.remainder,
            systems,
            agenda: Scheduler::restore(image.next_sequence, entries)
                .ok_or("a sequence number is repeated or too large")?,
            appointments: image.appointments,
            next_appointment: image.next_appointment,
            sources: image.sources,
            markets: image.markets,
            knowledge: image.knowledge,
            alarms: image.alarms,
            stores: image.stores,
            factory: image.factory,
            changed: image.changed,
        };
        engine.verify()?;
        Ok(engine)
    }
}

/// Simulation initialement en marche, à vitesse réelle. Les événements sont
/// transmis au fil de l'exécution sans conserver un historique en mémoire.
///
/// Une copie (`clone`) est une image complète et indépendante. Pour un fichier,
/// utiliser `sim_persistence`. Toute lecture par serde vérifie la cohérence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "EngineImage", into = "EngineImage")]
pub struct Engine {
    now: SimTime,
    step_size: SimDuration,
    paused: bool,
    numerator: NonZeroU32,
    denominator: NonZeroU32,
    remainder: u64,
    systems: BTreeMap<SystemId, System>,
    agenda: Scheduler<Action>,
    appointments: BTreeSet<AppointmentId>,
    next_appointment: u64,
    sources: Sources,
    markets: Markets,
    knowledge: Knowledge,
    alarms: Alarms,
    stores: Stores,
    factory: Factory,
    /// Un changement peut permettre à une machine de démarrer, ou à un niveau de passer
    /// son seuil.
    changed: bool,
}

impl Engine {
    /// Crée une simulation à l'origine, sans système.
    pub fn new(step_size: SimDuration) -> Self {
        Self {
            now: SimTime(0),
            step_size,
            paused: false,
            numerator: NonZeroU32::MIN,
            denominator: NonZeroU32::MIN,
            remainder: 0,
            systems: BTreeMap::new(),
            agenda: Scheduler::default(),
            appointments: BTreeSet::new(),
            next_appointment: 0,
            sources: Sources::default(),
            markets: Markets::default(),
            knowledge: Knowledge::default(),
            alarms: Alarms::default(),
            stores: Stores::default(),
            factory: Factory::default(),
            changed: false,
        }
    }

    /// Date de la dernière borne clôturée.
    pub fn now(&self) -> SimTime {
        self.now
    }

    /// Compare deux mondes sans leur pilotage : la pause, la vitesse, le pas et la
    /// fraction de temps réel en attente ne comptent pas.
    pub fn same_world(&self, other: &Self) -> bool {
        // Une liste complète : un nouveau champ devra choisir son côté.
        let Self {
            now,
            step_size: _,
            paused: _,
            numerator: _,
            denominator: _,
            remainder: _,
            systems,
            agenda,
            appointments,
            next_appointment,
            sources,
            markets,
            knowledge,
            alarms,
            stores,
            factory,
            changed,
        } = self;
        *now == other.now
            && *systems == other.systems
            && *agenda == other.agenda
            && *appointments == other.appointments
            && *next_appointment == other.next_appointment
            && *sources == other.sources
            && *markets == other.markets
            && *knowledge == other.knowledge
            && *alarms == other.alarms
            && *stores == other.stores
            && *factory == other.factory
            && *changed == other.changed
    }

    /// État du pilote.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Ignore les futurs budgets réels jusqu'à la reprise.
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Reprend avec le prochain intervalle réel fourni.
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Fixe le rapport temps simulé / temps réel. Un changement de rapport
    /// abandonne la fraction de nanoseconde de l'ancien régime.
    pub fn set_speed(&mut self, numerator: NonZeroU32, denominator: NonZeroU32) {
        if (numerator, denominator) != (self.numerator, self.denominator) {
            self.numerator = numerator;
            self.denominator = denominator;
            self.remainder = 0;
        }
    }

    /// Ajoute un système actif. La première échéance suit une période complète.
    pub fn register(&mut self, id: SystemId, period: SimDuration) -> Result<(), Error> {
        if self.systems.contains_key(&id) {
            return Err(Error::DuplicateSystem);
        }
        let first = self.now.checked_add(period).ok_or(Error::TimeOverflow)?;
        self.agenda
            .schedule(first, Phase::System, 0, id.0, Action::Update(id))
            .ok_or(Error::SequenceExhausted)?;
        self.systems.insert(
            id,
            System {
                period,
                enabled: true,
            },
        );
        Ok(())
    }

    /// Consulte l'activation d'un système enregistré.
    pub fn enabled(&self, id: SystemId) -> Option<bool> {
        self.systems.get(&id).map(|system| system.enabled)
    }

    /// Valide avant insertion. Les systèmes enregistrés ont une identité permanente.
    pub fn submit(&mut self, at: SimTime, command: Command) -> Result<Sequence, Error> {
        if at <= self.now {
            return Err(Error::ClosedTime);
        }
        match command {
            Command::SetEnabled(id, _) if !self.systems.contains_key(&id) => {
                return Err(Error::UnknownSystem);
            }
            Command::SetMachine(id, _)
            | Command::SetPriority(id, _)
            | Command::SetKeepInputs(id, _)
            | Command::Maintain(id)
            | Command::SetRecipe { machine: id, .. }
            | Command::SetCycles { machine: id, .. }
            | Command::SetBattery { machine: id, .. }
                if self.factory.status(id).is_none() =>
            {
                return Err(Error::UnknownMachine);
            }
            Command::Maintain(id) if self.factory.wear(id).is_none() => {
                return Err(Error::NoMaintenance);
            }
            Command::Trade(ref trade) => {
                self.markets.check(trade)?;
            }
            Command::SetPrices { market, ref prices } => self.check_prices(market, prices)?,
            Command::Observe {
                observer, subject, ..
            } => self.check_observer(observer, subject)?,
            Command::SetSource(id, _) if self.source(id).is_none() => {
                return Err(Error::UnknownSource);
            }
            Command::SetRecharge(id, _)
            | Command::SetRechargePriority { battery: id, .. }
            | Command::SetBatteryCapacity(id, _)
            | Command::SetBattery {
                battery: Some(id), ..
            } if self.battery(id).is_none() => {
                return Err(Error::UnknownBattery);
            }
            Command::SetAlarm(id, alarm) => self.check_alarm(id, alarm)?,
            Command::SetHeatLoad(id, _) | Command::SetCooling { circuit: id, .. }
                if self.circuit(id).is_none() =>
            {
                return Err(Error::UnknownCircuit);
            }
            Command::SetCooling { ref cooling, .. } if !is_cooling(cooling) => {
                return Err(Error::InvalidCooling);
            }
            _ => {}
        }
        self.agenda
            .schedule(at, Phase::Command, 0, 0, Action::Apply(command))
            .ok_or(Error::SequenceExhausted)
    }

    /// Prend un rendez-vous unique, signalé par [`Event::Due`] avant les commandes
    /// de la même date.
    ///
    /// # Errors
    /// Refuse une date déjà clôturée.
    pub fn schedule(&mut self, at: SimTime) -> Result<AppointmentId, Error> {
        if at <= self.now {
            return Err(Error::ClosedTime);
        }
        let id = AppointmentId(self.next_appointment);
        let next = self
            .next_appointment
            .checked_add(1)
            .ok_or(Error::SequenceExhausted)?;
        self.agenda
            .schedule(at, Phase::Completion, 0, id.0, Action::Meet(id))
            .ok_or(Error::SequenceExhausted)?;
        self.next_appointment = next;
        self.appointments.insert(id);
        Ok(id)
    }

    /// Annule un rendez-vous. Renvoie `false` s'il est déjà passé ou annulé.
    pub fn cancel(&mut self, id: AppointmentId) -> bool {
        self.appointments.remove(&id)
    }

    /// Ajoute une source d'arrivages : du stock livré à des dates tirées au hasard. Le
    /// premier arrivage suit un délai complet. Chacun est signalé par
    /// [`Event::Arrived`], avant les commandes de la même date.
    ///
    /// # Errors
    /// Refuse une description incohérente, ou une ressource que le lieu n'accepte pas.
    pub fn add_source(&mut self, source: Source) -> Result<SourceId, Error> {
        self.sources.add(self.now, source, &self.stores)
    }

    /// Arrête ou relance une source, sans changer son calendrier ni ses tirages.
    /// Pendant la simulation, préférer [`Command::SetSource`], qui est datée.
    ///
    /// # Errors
    /// Refuse une source inconnue.
    pub fn set_source(&mut self, id: SourceId, enabled: bool) -> Result<(), Error> {
        self.source(id).ok_or(Error::UnknownSource)?;
        self.sources.set_enabled(id, enabled);
        Ok(())
    }

    /// Lit l'état d'une source et la date de son prochain arrivage.
    pub fn source(&self, id: SourceId) -> Option<SourceState> {
        self.sources.state(id)
    }

    /// Ajoute un marché : une marchandise contre de l'argent, à un prix qui dépend du
    /// stock. Un client y vend ou y achète avec [`Command::Trade`].
    ///
    /// # Errors
    /// Refuse des barèmes incohérents, ou un lieu qui n'accepte pas la marchandise ou
    /// l'argent.
    pub fn add_market(&mut self, market: Market) -> Result<MarketId, Error> {
        self.markets.add(market, &self.stores)
    }

    /// Lit la description d'un marché et ses barèmes actuels.
    pub fn market(&self, id: MarketId) -> Option<&Market> {
        self.markets.get(id)
    }

    /// Calcule un échange à l'état présent, sans rien engager. Une demande datée peut
    /// obtenir un autre résultat, si les stocks ou les prix changent avant elle.
    ///
    /// # Errors
    /// Refuse un marché inconnu, ou un client qui a un lieu en commun avec lui.
    pub fn quote(&self, trade: &Trade) -> Result<Quote, Error> {
        self.markets.quote(trade, &self.stores)
    }

    /// Remplace les barèmes d'un marché. Pendant la simulation, préférer
    /// [`Command::SetPrices`], qui est datée.
    ///
    /// # Errors
    /// Refuse un marché inconnu ou des barèmes incohérents.
    pub fn set_prices(&mut self, id: MarketId, prices: Prices) -> Result<(), Error> {
        self.check_prices(id, &prices)?;
        self.markets.set_prices(id, prices);
        Ok(())
    }

    /// Ajoute un observateur, qui ne sait rien encore.
    pub fn add_observer(&mut self) -> ObserverId {
        self.knowledge.add()
    }

    /// Photographie un sujet à la date courante et envoie le résultat à un observateur,
    /// pour réagir à un événement déjà reçu. Sans délai, l'observation est connue au
    /// retour, sans événement. À une date choisie, préférer [`Command::Observe`].
    ///
    /// # Errors
    /// Refuse un observateur ou un sujet inconnu.
    pub fn observe(
        &mut self,
        observer: ObserverId,
        subject: Subject,
        delay: Option<SimDuration>,
    ) -> Result<(), Error> {
        self.check_observer(observer, subject)?;
        self.send(observer, subject, delay);
        Ok(())
    }

    /// Dernière observation reçue sur un sujet. `None` : rien n'a été reçu.
    pub fn known(&self, observer: ObserverId, subject: Subject) -> Option<&Observation> {
        let message = self.knowledge.known(observer, subject)?;
        Some(&message.observation)
    }

    /// Tout ce que sait un observateur : une observation par sujet.
    pub fn observations(&self, observer: ObserverId) -> impl Iterator<Item = &Observation> {
        self.knowledge.of(observer)
    }

    /// Calcule un échange d'après le dernier état reçu du marché. Le client est pris dans
    /// son état présent. `None` : l'observateur n'a rien reçu sur ce marché.
    ///
    /// # Errors
    /// Refuse un observateur inconnu, et les mêmes demandes que [`Engine::quote`].
    pub fn estimate(&self, observer: ObserverId, trade: &Trade) -> Result<Option<Quote>, Error> {
        self.check_observer(observer, Subject::Market(trade.market))?;
        self.markets.check(trade)?;
        let Some(message) = self.knowledge.known(observer, Subject::Market(trade.market)) else {
            return Ok(None);
        };
        let (Facts::Market(view), Some(prices)) = (&message.observation.facts, &message.prices) else {
            return Ok(None);
        };
        self.markets.estimate(trade, view, prices, &self.stores).map(Some)
    }

    /// Surveille un stock ou une batterie. Chaque passage sous le seuil, puis chaque retour,
    /// donne [`Event::LevelLow`] à sa date exacte. Un niveau déjà bas ne donne pas
    /// d'événement : lire [`Engine::alarm`]. Chaque seuil est relu à chaque changement du
    /// monde : en garder quelques dizaines, pas un par objet.
    ///
    /// # Errors
    /// Refuse un stock ou une batterie inconnus.
    pub fn add_alarm(&mut self, alarm: Alarm) -> Result<AlarmId, Error> {
        self.check_level(alarm)?;
        self.changed = true;
        self.alarms
            .add(alarm, self.now, &self.stores, &self.factory)
            .ok_or(Error::UnknownStock)
    }

    /// Remplace un seuil, par exemple après un changement de capacité. Si le niveau est
    /// bas pour l'un et pas pour l'autre, la prochaine avance le signale. Pendant la
    /// simulation, préférer [`Command::SetAlarm`], qui est datée.
    ///
    /// # Errors
    /// Refuse un seuil, un stock ou une batterie inconnus.
    pub fn set_alarm(&mut self, id: AlarmId, alarm: Alarm) -> Result<(), Error> {
        self.check_alarm(id, alarm)?;
        self.changed |= self.alarms.set(id, alarm) == Some(true);
        Ok(())
    }

    /// Lit un seuil et le dernier état signalé.
    pub fn alarm(&self, id: AlarmId) -> Option<AlarmState> {
        self.alarms.state(id)
    }

    /// Lit un stock et estime ses débits, au rythme des cycles en cours. `None` : ce lieu
    /// n'accepte pas cette ressource. Parcourt toutes les machines : réserver à l'affichage.
    pub fn stock_gauge(&self, place: InventoryId, resource: ResourceId) -> Option<StockGauge> {
        let (entering, leaving) = self.factory.stock_flows(place, resource);
        Some(StockGauge {
            balance: self.stores.balance(place, resource)?,
            room: self.stores.room_for(place, resource)?,
            entering,
            leaving,
        })
    }

    fn check_alarm(&self, id: AlarmId, alarm: Alarm) -> Result<(), Error> {
        self.alarm(id).ok_or(Error::UnknownAlarm)?;
        self.check_level(alarm)
    }

    fn check_level(&self, alarm: Alarm) -> Result<(), Error> {
        match alarm {
            Alarm::Stock { place, resource, .. } if self.stores.balance(place, resource).is_none() => {
                Err(Error::UnknownStock)
            }
            Alarm::Battery { battery, .. } if self.battery(battery).is_none() => Err(Error::UnknownBattery),
            _ => Ok(()),
        }
    }

    fn check_observer(&self, observer: ObserverId, subject: Subject) -> Result<(), Error> {
        if !self.knowledge.contains(observer) {
            return Err(Error::UnknownObserver);
        }
        self.check_subject(subject)
    }

    fn check_subject(&self, subject: Subject) -> Result<(), Error> {
        match subject {
            Subject::Market(id) if self.market(id).is_none() => Err(Error::UnknownMarket),
            Subject::Machine(id) if self.machine(id).is_none() => Err(Error::UnknownMachine),
            Subject::Stock { place, resource } if self.stores.balance(place, resource).is_none() => {
                Err(Error::UnknownStock)
            }
            _ => Ok(()),
        }
    }

    /// Envoie l'état présent d'un sujet. Rend l'observation si elle est reçue aussitôt.
    fn send(
        &mut self,
        observer: ObserverId,
        subject: Subject,
        delay: Option<SimDuration>,
    ) -> Option<(Observation, bool)> {
        let received = delay.map_or(Some(self.now), |delay| self.now.checked_add(delay))?;
        let (facts, prices) = match subject {
            Subject::Market(id) => {
                let market = self.market(id)?;
                (
                    Facts::Market(market.view(&self.stores)),
                    Some(market.prices.clone()),
                )
            }
            Subject::Stock { place, resource } => {
                let balance = self.stores.balance(place, resource)?;
                let facts = Facts::Stock {
                    total: balance.total,
                    free: balance.free(),
                    room: self.stores.room_for(place, resource)?,
                };
                (facts, None)
            }
            Subject::Machine(id) => (Facts::Machine(self.machine(id)?), None),
        };
        let observation = Observation {
            observer,
            subject,
            sent: self.now,
            received,
            facts,
        };
        self.knowledge.send(observation, prices)
    }

    fn check_prices(&self, id: MarketId, prices: &Prices) -> Result<(), Error> {
        self.market(id).ok_or(Error::UnknownMarket)?;
        if prices.is_consistent() {
            Ok(())
        } else {
            Err(Error::InvalidMarket)
        }
    }

    /// Lit les stocks.
    pub fn stores(&self) -> &Stores {
        &self.stores
    }

    /// Modifie les stocks entre deux avances, surtout pour préparer le monde.
    /// Pendant la simulation, préférer [`Command::Transfer`], qui est datée.
    pub fn stores_mut(&mut self) -> &mut Stores {
        self.changed = true;
        &mut self.stores
    }

    /// Ajoute une machine en service. Elle démarre à la prochaine avance, à la
    /// date courante, si elle dispose de tout.
    pub fn add_machine(&mut self, recipe: Recipe, from: InventoryId, to: InventoryId) -> MachineId {
        self.changed = true;
        self.factory.add_machine(recipe, from, to)
    }

    /// Fixe le nombre de cycles encore à commencer, pour une commande de taille
    /// connue. `None` : sans fin. Le cycle en cours n'est pas compté. Pendant la
    /// simulation, préférer [`Command::SetCycles`], qui est datée.
    ///
    /// # Errors
    /// Refuse une machine inconnue.
    pub fn set_cycles(&mut self, id: MachineId, cycles: Option<u64>) -> Result<(), Error> {
        if !self.factory.set_cycles(id, cycles) {
            return Err(Error::UnknownMachine);
        }
        self.changed = true;
        Ok(())
    }

    /// Fixe le rang de départ d'une machine : la plus petite valeur se sert
    /// d'abord, puis l'ordre de création départage. Vaut 0 au départ. Pendant la
    /// simulation, préférer [`Command::SetPriority`], qui est datée.
    ///
    /// # Errors
    /// Refuse une machine inconnue.
    pub fn set_priority(&mut self, id: MachineId, priority: u32) -> Result<(), Error> {
        let changed = self
            .factory
            .set_priority(id, priority)
            .ok_or(Error::UnknownMachine)?;
        self.changed |= changed;
        Ok(())
    }

    /// Choisit si une machine bloquée garde les entrées déjà libres qu'elle
    /// consommera. Les machines qui passent après elle ne peuvent pas les prendre ;
    /// un transfert le peut. Ce que le cycle rend au même lieu, comme un outil,
    /// n'est pas gardé. Faux au départ. Pendant la simulation, préférer
    /// [`Command::SetKeepInputs`], qui est datée.
    ///
    /// # Errors
    /// Refuse une machine inconnue.
    pub fn set_keep_inputs(&mut self, id: MachineId, keep: bool) -> Result<(), Error> {
        let changed = self
            .factory
            .set_keep_inputs(id, keep)
            .ok_or(Error::UnknownMachine)?;
        self.changed |= changed;
        Ok(())
    }

    /// Change la recette et les lieux d'une machine, pour ses prochains cycles : un
    /// robot qui passe à un autre minerai reste la même machine, avec son usure, sa
    /// batterie, son rang et son nombre de cycles. Le cycle en cours se termine comme
    /// prévu. Pendant la simulation, préférer [`Command::SetRecipe`], qui est datée.
    ///
    /// # Errors
    /// Refuse une machine inconnue.
    pub fn set_recipe(
        &mut self,
        id: MachineId,
        recipe: Recipe,
        from: InventoryId,
        to: InventoryId,
    ) -> Result<(), Error> {
        if !self.factory.set_recipe(id, recipe, from, to) {
            return Err(Error::UnknownMachine);
        }
        self.changed = true;
        Ok(())
    }

    /// Fixe l'entretien d'une machine : elle s'use d'une unité par cycle terminé et
    /// s'arrête à la limite, avec la cause [`Blocked::Worn`], jusqu'à un entretien
    /// demandé par [`Command::Maintain`]. `None` : elle ne s'use pas.
    ///
    /// # Errors
    /// Refuse une machine inconnue, ou un changement pendant un entretien.
    pub fn set_maintenance(&mut self, id: MachineId, maintenance: Option<Maintenance>) -> Result<(), Error> {
        match self.factory.set_maintenance(id, maintenance) {
            None => Err(Error::UnknownMachine),
            Some(false) => Err(Error::MaintenanceRunning),
            Some(true) => {
                self.changed = true;
                Ok(())
            }
        }
    }

    /// Lit l'usure d'une machine. `None` : machine inconnue ou sans entretien.
    pub fn wear(&self, id: MachineId) -> Option<Wear> {
        self.factory.wear(id)
    }

    /// Ajoute une batterie, pour une machine ou un groupe. Voir [`Engine::set_battery`].
    pub fn add_battery(&mut self, battery: Battery) -> BatteryId {
        self.factory.add_battery(self.now, battery)
    }

    /// Alimente une machine par une batterie, ou par l'alimentation commune avec
    /// `None`. Un cycle commence seulement si la batterie contient déjà toute son
    /// énergie : il ne s'arrête donc jamais en route. Un cycle en cours garde sa
    /// source. Une machine sur batterie ne dépend plus de
    /// [`Engine::set_power_limit`] ni de [`Engine::set_energy_budget`]. Pendant la
    /// simulation, préférer [`Command::SetBattery`], qui est datée.
    ///
    /// # Errors
    /// Refuse une machine ou une batterie inconnue.
    pub fn set_battery(&mut self, id: MachineId, battery: Option<BatteryId>) -> Result<(), Error> {
        if battery.is_some_and(|battery| self.battery(battery).is_none()) {
            return Err(Error::UnknownBattery);
        }
        if !self.factory.set_battery(id, battery) {
            return Err(Error::UnknownMachine);
        }
        self.changed = true;
        Ok(())
    }

    /// Change la capacité d'une batterie, par exemple pour un modèle plus grand. Elle garde
    /// au moins l'énergie promise aux cycles en cours ; la charge en trop est perdue.
    /// Pendant la simulation, préférer [`Command::SetBatteryCapacity`], qui est datée.
    ///
    /// # Errors
    /// Refuse une batterie inconnue.
    pub fn set_battery_capacity(&mut self, id: BatteryId, capacity: Energy) -> Result<(), Error> {
        self.resize_battery(id, capacity)
            .map(drop)
            .ok_or(Error::UnknownBattery)
    }

    /// Nouvelle capacité, si elle a changé.
    fn resize_battery(&mut self, id: BatteryId, capacity: Energy) -> Option<Option<Energy>> {
        let previous = self.battery(id)?.capacity;
        let capacity = self.factory.set_battery_capacity(self.now, id, capacity)?;
        self.changed |= capacity != previous;
        Some((capacity != previous).then_some(capacity))
    }

    /// Fixe la puissance de recharge d'une batterie, nulle si elle est débranchée.
    /// Cette puissance a sa propre source, sauf si [`Engine::set_recharge_priority`] la
    /// branche sur l'alimentation commune : c'est alors un maximum. Pendant la simulation, préférer
    /// [`Command::SetRecharge`], qui est datée.
    ///
    /// # Errors
    /// Refuse une batterie inconnue.
    pub fn set_recharge(&mut self, id: BatteryId, power: Power) -> Result<(), Error> {
        let changed = self
            .factory
            .set_recharge(self.now, id, power)
            .ok_or(Error::UnknownBattery)?;
        self.changed |= changed;
        Ok(())
    }

    /// Branche la recharge d'une batterie sur l'alimentation commune, à un rang, ou lui
    /// rend sa propre source avec `None`, comme au départ. Les machines et les recharges
    /// se servent par rang, le plus petit d'abord ; à rang égal, les machines passent
    /// avant. Une recharge prend ce qui reste, même moins que demandé, et cède sa
    /// puissance dès qu'une machine de rang plus petit ou égal peut partir. Pendant la
    /// simulation, préférer [`Command::SetRechargePriority`], qui est datée.
    ///
    /// # Errors
    /// Refuse une batterie inconnue.
    pub fn set_recharge_priority(&mut self, id: BatteryId, priority: Option<u32>) -> Result<(), Error> {
        let changed = self
            .factory
            .set_recharge_priority(self.now, id, priority)
            .ok_or(Error::UnknownBattery)?;
        self.changed |= changed;
        Ok(())
    }

    /// Lit une batterie à la date courante.
    pub fn battery(&self, id: BatteryId) -> Option<BatteryState> {
        self.factory.battery(self.now, id)
    }

    /// Ajoute un circuit thermique, qui reçoit la chaleur d'une ou plusieurs machines.
    /// Voir [`Engine::set_circuit`]. Une chaleur de départ déjà au-dessus du seuil
    /// d'alerte ne donne pas d'événement.
    ///
    /// # Errors
    /// Refuse des paliers qui ne sont pas dans l'ordre.
    pub fn add_circuit(&mut self, circuit: Circuit) -> Result<CircuitId, Error> {
        self.factory
            .add_circuit(self.now, circuit)
            .ok_or(Error::InvalidCooling)
    }

    /// Relie une machine à un circuit thermique, ou à aucun avec `None`. Ses cycles y
    /// versent leur chaleur. Au-dessus de la limite de la machine, elle ne commence plus
    /// de cycle, avec la cause [`Blocked::Heat`], et repart dès que le circuit est
    /// assez froid. Un cycle commencé se termine toujours, et un entretien reste possible.
    /// Un cycle en cours garde son circuit.
    ///
    /// # Errors
    /// Refuse une machine ou un circuit inconnu.
    pub fn set_circuit(&mut self, id: MachineId, link: Option<HeatLink>) -> Result<(), Error> {
        if link.is_some_and(|link| self.circuit(link.circuit).is_none()) {
            return Err(Error::UnknownCircuit);
        }
        if !self.factory.set_circuit(id, link) {
            return Err(Error::UnknownMachine);
        }
        self.changed = true;
        Ok(())
    }

    /// Fixe la chaleur versée dans un circuit par autre chose que les machines : un
    /// moteur, un habitat, le soleil. Pendant la simulation, préférer
    /// [`Command::SetHeatLoad`], qui est datée.
    ///
    /// # Errors
    /// Refuse un circuit inconnu.
    pub fn set_heat_load(&mut self, id: CircuitId, power: Power) -> Result<(), Error> {
        let changed = self
            .factory
            .set_heat_load(self.now, id, power)
            .ok_or(Error::UnknownCircuit)?;
        self.changed |= changed;
        Ok(())
    }

    /// Remplace les paliers de refroidissement d'un circuit. Pendant la simulation,
    /// préférer [`Command::SetCooling`], qui est datée.
    ///
    /// # Errors
    /// Refuse un circuit inconnu, ou des paliers qui ne sont pas dans l'ordre.
    pub fn set_cooling(&mut self, id: CircuitId, cooling: Vec<CoolingStep>) -> Result<(), Error> {
        self.circuit(id).ok_or(Error::UnknownCircuit)?;
        let changed = self
            .factory
            .set_cooling(self.now, id, cooling)
            .ok_or(Error::InvalidCooling)?;
        self.changed |= changed;
        Ok(())
    }

    /// Lit un circuit thermique à la date courante.
    pub fn circuit(&self, id: CircuitId) -> Option<CircuitState> {
        self.factory.circuit(self.now, id)
    }

    /// Lit l'état d'une machine.
    pub fn machine(&self, id: MachineId) -> Option<Status> {
        self.factory.status(id)
    }

    /// Fixe la puissance commune aux machines et aux recharges branchées dessus. `None` :
    /// sans limite. Pendant la simulation, préférer [`Command::SetPowerLimit`], qui est datée.
    pub fn set_power_limit(&mut self, limit: Option<Power>) {
        self.changed = true;
        self.factory.set_power_limit(limit);
    }

    /// Fixe l'énergie totale utilisable depuis le début. `None` : sans limite.
    pub fn set_energy_budget(&mut self, budget: Option<Energy>) {
        self.changed = true;
        self.factory.set_energy_budget(budget);
    }

    /// Puissance prise à l'alimentation commune par les machines en marche et par les
    /// recharges qui y sont branchées. Peut dépasser une limite qui vient de baisser.
    pub fn power_used(&self) -> Power {
        self.factory.power_used()
    }

    /// Énergie prise à l'alimentation commune jusqu'à la date courante. Une batterie
    /// y compte par sa recharge, si elle est branchée dessus, et jamais par ses cycles.
    pub fn energy_used(&self) -> Energy {
        self.factory.energy_used(self.now)
    }

    /// Ressources citées par les stocks, les machines et les commandes en attente.
    pub fn resources(&self) -> BTreeSet<ResourceId> {
        let mut found = BTreeSet::new();
        self.clone().visit_resources(&mut |resource| {
            found.insert(*resource);
        });
        found
    }

    /// Remplace les identifiants des ressources, quand le catalogue a changé.
    /// Renvoie `false`, sans rien changer, si une ressource citée est absente de
    /// la table ou si deux ressources recevraient le même identifiant.
    pub fn renumber_resources(&mut self, table: &BTreeMap<ResourceId, ResourceId>) -> bool {
        let used = self.resources();
        let targets: BTreeSet<_> = used.iter().filter_map(|id| table.get(id)).collect();
        if targets.len() != used.len() {
            return false;
        }
        self.visit_resources(&mut |resource| {
            if let Some(new) = table.get(resource) {
                *resource = *new;
            }
        });
        true
    }

    fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        self.stores.visit_resources(visit);
        self.sources.visit_resources(visit);
        self.markets.visit_resources(visit);
        self.knowledge.visit_resources(visit);
        self.alarms.visit_resources(visit);
        self.factory.visit_resources(visit);
        for action in self.agenda.actions_mut() {
            if let Action::Apply(command) = action {
                command.visit_resources(visit);
            }
        }
    }

    /// Cohérence entre les parties d'une image lue.
    fn verify(&self) -> Result<(), &'static str> {
        if self.remainder >= u64::from(self.denominator.get()) {
            return Err("the time remainder is too large");
        }
        if !self.factory.agrees_with(self.now, &self.stores) {
            return Err(
                "a running cycle, a battery or a heat circuit does not match the date or its reservation",
            );
        }
        if self.sources.next_date().is_some_and(|next| next <= self.now) {
            return Err("an arrival is planned at a closed date");
        }
        if !self.markets.are_consistent(&self.stores) {
            return Err("the description of a market is not consistent");
        }
        if !self
            .knowledge
            .fits(self.now, |subject| self.check_subject(subject).is_ok())
        {
            return Err("an observation is not consistent");
        }
        if !self
            .alarms
            .fits(self.now, &self.stores, &self.factory, !self.changed)
        {
            return Err("a watched level is not consistent");
        }
        let (mut updates, mut meetings) = (BTreeSet::new(), BTreeSet::new());
        for (key, action) in self.agenda.entries() {
            if key.at <= self.now {
                return Err("the agenda contains a closed date");
            }
            let valid = match *action {
                Action::Apply(Command::SetEnabled(id, _)) => self.systems.contains_key(&id),
                Action::Apply(
                    Command::SetMachine(id, _)
                    | Command::SetPriority(id, _)
                    | Command::SetKeepInputs(id, _)
                    | Command::Maintain(id)
                    | Command::SetRecipe { machine: id, .. }
                    | Command::SetCycles { machine: id, .. },
                ) => self.factory.status(id).is_some(),
                Action::Apply(Command::Trade(ref trade)) => self.markets.check(trade).is_ok(),
                Action::Apply(Command::Observe {
                    observer, subject, ..
                }) => self.check_observer(observer, subject).is_ok(),
                Action::Apply(Command::SetPrices { market, ref prices }) => {
                    self.check_prices(market, prices).is_ok()
                }
                Action::Apply(Command::SetBattery { machine, battery }) => {
                    self.machine(machine).is_some()
                        && battery.is_none_or(|battery| self.battery(battery).is_some())
                }
                Action::Apply(Command::SetAlarm(id, alarm)) => self.check_alarm(id, alarm).is_ok(),
                Action::Apply(Command::SetSource(id, _)) => self.source(id).is_some(),
                Action::Apply(
                    Command::SetRecharge(id, _)
                    | Command::SetRechargePriority { battery: id, .. }
                    | Command::SetBatteryCapacity(id, _),
                ) => self.battery(id).is_some(),
                Action::Apply(Command::SetHeatLoad(id, _)) => self.circuit(id).is_some(),
                Action::Apply(Command::SetCooling { circuit, ref cooling }) => {
                    self.circuit(circuit).is_some() && is_cooling(cooling)
                }
                Action::Apply(
                    Command::Transfer(..)
                    | Command::TransferAll(_)
                    | Command::SetCapacity { .. }
                    | Command::LimitSpace { .. }
                    | Command::SetPowerLimit { .. },
                ) => true,
                Action::Update(id) => {
                    updates.insert(id)
                        && self.systems.get(&id).is_some_and(|system| {
                            self.now
                                .checked_add(system.period)
                                .is_none_or(|last| key.at <= last)
                        })
                }
                Action::Meet(id) => id.0 < self.next_appointment && meetings.insert(id),
            };
            if !valid {
                return Err("the agenda contains an unknown or repeated target");
            }
        }
        if !self.appointments.is_subset(&meetings) {
            return Err("an appointment is missing from the agenda");
        }
        // Un système ne perd son rendez-vous qu'aux limites du calcul.
        let lost = self
            .systems
            .iter()
            .any(|(id, system)| !updates.contains(id) && self.now.checked_add(system.period).is_some());
        if lost && self.agenda.next_sequence() != u64::MAX {
            return Err("a periodic system is missing from the agenda");
        }
        Ok(())
    }

    /// Avance en pause d'un seul pas de référence.
    pub fn step(&mut self, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        if !self.paused {
            return Err(Error::Running);
        }
        let target = self.now.checked_add(self.step_size).ok_or(Error::TimeOverflow)?;
        self.advance(target, emit);
        Ok(())
    }

    /// Convertit un intervalle réel fourni par l'hôte en temps simulé.
    pub fn drive(
        &mut self,
        elapsed: std::time::Duration,
        emit: impl FnMut(SimTime, Event),
    ) -> Result<(), Error> {
        if self.paused {
            return Ok(());
        }
        // Même Duration::MAX en nanosecondes multipliée par un u32 tient sur 128 bits.
        let budget = elapsed.as_nanos() * u128::from(self.numerator.get()) + u128::from(self.remainder);
        let divisor = u128::from(self.denominator.get());
        let delta = u64::try_from(budget / divisor).map_err(|_| Error::TimeOverflow)?;
        let target = self.now.0.checked_add(delta).ok_or(Error::TimeOverflow)?;
        self.remainder = (budget % divisor) as u64;
        self.advance(SimTime(target), emit);
        Ok(())
    }

    /// Avance sans attente jusqu'à la cible incluse. En pause, conserve la date.
    pub fn run_until(&mut self, target: SimTime, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        if target < self.now {
            return Err(Error::PastTarget);
        }
        if !self.paused {
            self.advance(target, emit);
        }
        Ok(())
    }

    /// À chaque date : alertes de chaleur, fins de cycle, arrivages, observations
    /// reçues, rendez-vous, commandes, systèmes, départs, puis niveaux surveillés.
    fn advance(&mut self, target: SimTime, mut emit: impl FnMut(SimTime, Event)) {
        self.start_machines(&mut emit);
        while let Some(at) = [
            self.factory.next_finish(),
            self.factory.next_alert(),
            self.factory.next_retry(),
            self.sources.next_date(),
            self.knowledge.next_date(),
            self.alarms.next_date(),
            self.agenda.next_date(),
        ]
        .into_iter()
        .flatten()
        .min()
        .filter(|at| *at <= target)
        {
            self.now = at;
            self.changed |= [self.factory.next_retry(), self.alarms.next_date()].contains(&Some(at));
            for change in self.factory.finish_due(at, &mut self.stores) {
                self.changed = true;
                emit(at, change.into());
            }
            while let Some(arrival) = self.sources.deliver(at, &mut self.stores) {
                if let Some(event) = arrival {
                    self.changed = true;
                    emit(at, event);
                }
            }
            while let Some((observation, latest)) = self.knowledge.receive(at) {
                emit(at, Event::Observed { observation, latest });
            }
            while let Some((_, sequence, action)) = self.agenda.pop_due(at) {
                match action {
                    Action::Apply(command) => self.apply(command, sequence, &mut emit),
                    Action::Update(id) => self.update(id, &mut emit),
                    Action::Meet(id) => {
                        if self.appointments.remove(&id) {
                            emit(at, Event::Due(id));
                        }
                    }
                }
            }
            self.start_machines(&mut emit);
        }
        self.now = target;
    }

    fn start_machines(&mut self, emit: &mut impl FnMut(SimTime, Event)) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        for change in self.factory.start_ready(self.now, &mut self.stores) {
            emit(self.now, change.into());
        }
        self.alarms
            .review(self.now, &self.stores, &self.factory, |id, low| {
                emit(self.now, Event::LevelLow(id, low));
            });
    }

    fn resized(
        &mut self,
        result: Result<(), Refusal>,
        event: Event,
        sequence: Sequence,
        emit: &mut impl FnMut(SimTime, Event),
    ) {
        match result {
            Ok(()) => {
                self.changed = true;
                emit(self.now, event);
            }
            Err(refusal) => emit(self.now, Event::Refused(sequence, refusal)),
        }
    }

    fn transfer(
        &mut self,
        moves: &[(Line, InventoryId)],
        sequence: Sequence,
        emit: &mut impl FnMut(SimTime, Event),
    ) {
        match self.stores.transfer_all(moves) {
            Ok(()) => {
                self.changed = true;
                emit(self.now, Event::Transferred(sequence));
            }
            Err(refusal) => emit(self.now, Event::Refused(sequence, refusal)),
        }
    }

    fn apply(&mut self, command: Command, sequence: Sequence, emit: &mut impl FnMut(SimTime, Event)) {
        match command {
            Command::SetEnabled(id, enabled) => {
                if let Some(system) = self.systems.get_mut(&id)
                    && system.enabled != enabled
                {
                    system.enabled = enabled;
                    emit(self.now, Event::EnabledChanged(id, enabled));
                }
            }
            Command::SetMachine(id, enabled) => {
                if self.factory.set_enabled(id, enabled) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::MachineChanged(id, enabled));
                }
            }
            Command::SetPriority(id, priority) => {
                if self.factory.set_priority(id, priority) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::PriorityChanged(id, priority));
                }
            }
            Command::SetKeepInputs(id, keep) => {
                if self.factory.set_keep_inputs(id, keep) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::KeepInputsChanged(id, keep));
                }
            }
            Command::SetCycles { machine, cycles } => {
                if self.factory.set_cycles(machine, cycles) {
                    self.changed = true;
                    emit(self.now, Event::CyclesChanged(machine, cycles));
                }
            }
            Command::SetRecipe {
                machine,
                recipe,
                from,
                to,
            } => {
                if self.factory.set_recipe(machine, recipe, from, to) {
                    self.changed = true;
                    emit(self.now, Event::RecipeChanged(machine));
                }
            }
            Command::Maintain(id) => {
                self.changed |= self.factory.maintain(id) == Some(true);
            }
            Command::SetSource(id, enabled) => {
                if self.sources.set_enabled(id, enabled) {
                    emit(self.now, Event::SourceChanged(id, enabled));
                }
            }
            Command::SetBattery { machine, battery } => {
                if self.factory.set_battery(machine, battery) {
                    self.changed = true;
                    emit(self.now, Event::BatteryChanged(machine, battery));
                }
            }
            Command::SetBatteryCapacity(id, capacity) => {
                if let Some(Some(capacity)) = self.resize_battery(id, capacity) {
                    emit(self.now, Event::BatteryCapacityChanged(id, capacity));
                }
            }
            Command::SetCapacity {
                place,
                resource,
                capacity,
            } => {
                let result = self.stores.set_capacity(place, resource, capacity);
                let event = Event::CapacityChanged {
                    place,
                    resource,
                    capacity,
                };
                self.resized(result, event, sequence, emit);
            }
            Command::LimitSpace { place, capacity } => {
                let result = self.stores.limit_space(place, capacity);
                self.resized(result, Event::SpaceChanged(place, capacity), sequence, emit);
            }
            Command::SetAlarm(id, alarm) => {
                if self.alarms.set(id, alarm) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::AlarmChanged(id));
                }
            }
            Command::SetRecharge(id, power) => {
                if self.factory.set_recharge(self.now, id, power) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::RechargeChanged(id, power));
                }
            }
            Command::SetRechargePriority { battery, priority } => {
                if self.factory.set_recharge_priority(self.now, battery, priority) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::RechargePriorityChanged(battery, priority));
                }
            }
            Command::SetPowerLimit { limit } => {
                if self.factory.set_power_limit(limit) {
                    self.changed = true;
                    emit(self.now, Event::PowerLimitChanged(limit));
                }
            }
            Command::SetHeatLoad(id, power) => {
                if self.factory.set_heat_load(self.now, id, power) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::HeatLoadChanged(id, power));
                }
            }
            Command::SetCooling { circuit, cooling } => {
                if self.factory.set_cooling(self.now, circuit, cooling) == Some(true) {
                    self.changed = true;
                    emit(self.now, Event::CoolingChanged(circuit));
                }
            }
            Command::Trade(trade) => {
                if let Some(quote) = self.markets.trade(&trade, &mut self.stores) {
                    self.changed |= quote.amount > 0;
                    emit(self.now, Event::Traded(sequence, quote));
                }
            }
            Command::SetPrices { market, prices } => {
                if self.markets.set_prices(market, prices) {
                    emit(self.now, Event::PricesChanged(market));
                }
            }
            Command::Observe {
                observer,
                subject,
                delay,
            } => {
                if let Some((observation, latest)) = self.send(observer, subject, delay) {
                    emit(self.now, Event::Observed { observation, latest });
                }
            }
            Command::Transfer(line, to) => self.transfer(&[(line, to)], sequence, emit),
            Command::TransferAll(moves) => self.transfer(&moves, sequence, emit),
        }
    }

    fn update(&mut self, id: SystemId, emit: &mut impl FnMut(SimTime, Event)) {
        let Some(system) = self.systems.get(&id) else {
            return;
        };
        if system.enabled {
            emit(self.now, Event::Tick(id));
        }
        // Au-delà de la dernière date représentable, il n'y a plus de réveil.
        if let Some(next) = self.now.checked_add(system.period)
            && self
                .agenda
                .schedule(next, Phase::System, 0, id.0, Action::Update(id))
                .is_none()
        {
            emit(self.now, Event::ScheduleExhausted(id));
        }
    }
}

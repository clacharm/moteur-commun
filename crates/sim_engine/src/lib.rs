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

use sim_core::{Phase, Scheduler};
pub use sim_core::{Sequence, SimDuration, SimTime};
use sim_industry::{Blocked, Change, Factory, MachineId, Recipe, Status};
use sim_resources::{InventoryId, Line, Refusal, Stores};
use sim_units::{Energy, Power};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

/// Identifiant stable fourni par le scénario.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SystemId(pub u64);

/// Rendez-vous unique. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppointmentId(u64);

/// Demande appliquée avant les calculs périodiques de la même date.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Command {
    /// Active ou suspend les appels sans décaler leur calendrier.
    SetEnabled(SystemId, bool),
    /// Met en service ou arrête une machine. Le cycle en cours se termine.
    SetMachine(MachineId, bool),
    /// Déplace une quantité libre vers un autre lieu.
    Transfer(Line, InventoryId),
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
    /// Une machine ne peut pas commencer. Émis une fois par cause.
    Blocked(MachineId, Blocked),
    /// Une machine est mise en service ou arrêtée.
    MachineChanged(MachineId, bool),
    /// Un transfert demandé a été fait.
    Transferred(Sequence),
    /// Un transfert demandé était impossible à sa date. Rien n'a changé.
    Refused(Sequence, Refusal),
}

/// Fichiers de langue du moteur, à joindre à ceux de l’application.
pub const LOCALES: &[&str] = &[
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

/// Erreur de configuration, de commande ou de pilotage.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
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
            Self::TimeOverflow => "horizon temporel dépassé",
            Self::SequenceExhausted => "séquences épuisées",
            Self::Running => "mettre en pause avant le pas manuel",
        })
    }
}
impl std::error::Error for Error {}

#[derive(Debug)]
enum Action {
    Apply(Command),
    Update(SystemId),
    Meet(AppointmentId),
}

#[derive(Debug)]
struct System {
    period: SimDuration,
    enabled: bool,
}

/// Simulation initialement en marche, à vitesse réelle. Les événements sont
/// transmis au fil de l'exécution sans conserver un historique en mémoire.
#[derive(Debug)]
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
    stores: Stores,
    factory: Factory,
    /// Un changement peut permettre à une machine de démarrer.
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
            stores: Stores::default(),
            factory: Factory::default(),
            changed: false,
        }
    }

    /// Date de la dernière borne clôturée.
    pub fn now(&self) -> SimTime {
        self.now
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
            Command::SetMachine(id, _) if self.factory.status(id).is_none() => {
                return Err(Error::UnknownMachine);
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
    /// connue. `None` : sans fin. Le cycle en cours n'est pas compté.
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

    /// Lit l'état d'une machine.
    pub fn machine(&self, id: MachineId) -> Option<Status> {
        self.factory.status(id)
    }

    /// Fixe la puissance commune aux machines. `None` : sans limite.
    pub fn set_power_limit(&mut self, limit: Option<Power>) {
        self.changed = true;
        self.factory.set_power_limit(limit);
    }

    /// Fixe l'énergie totale utilisable depuis le début. `None` : sans limite.
    pub fn set_energy_budget(&mut self, budget: Option<Energy>) {
        self.changed = true;
        self.factory.set_energy_budget(budget);
    }

    /// Puissance prise par les machines en marche.
    pub fn power_used(&self) -> Power {
        self.factory.power_used()
    }

    /// Énergie consommée jusqu'à la date courante.
    pub fn energy_used(&self) -> Energy {
        self.factory.energy_used(self.now)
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

    /// À chaque date : fins de cycle, rendez-vous, commandes, systèmes, puis départs.
    fn advance(&mut self, target: SimTime, mut emit: impl FnMut(SimTime, Event)) {
        self.start_machines(&mut emit);
        while let Some(at) = [self.factory.next_finish(), self.agenda.next_date()]
            .into_iter()
            .flatten()
            .min()
            .filter(|at| *at <= target)
        {
            self.now = at;
            for id in self.factory.finish_due(at, &mut self.stores) {
                self.changed = true;
                emit(at, Event::Finished(id));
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
            emit(
                self.now,
                match change {
                    Change::Started(id) => Event::Started(id),
                    Change::Blocked(id, cause) => Event::Blocked(id, cause),
                },
            );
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
            Command::Transfer(line, to) => match self.stores.transfer(line, to) {
                Ok(()) => {
                    self.changed = true;
                    emit(self.now, Event::Transferred(sequence));
                }
                Err(refusal) => emit(self.now, Event::Refused(sequence, refusal)),
            },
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

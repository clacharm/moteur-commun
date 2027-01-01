//! Pilotage déterministe de systèmes périodiques.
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
use std::{collections::BTreeMap, num::NonZeroU32};

/// Identifiant stable fourni par le scénario.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SystemId(pub u64);

/// Demande appliquée avant les calculs périodiques de la même date.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Command {
    /// Active ou suspend les appels sans décaler leur calendrier.
    SetEnabled(SystemId, bool),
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
        let Command::SetEnabled(id, _) = command;
        if !self.systems.contains_key(&id) {
            return Err(Error::UnknownSystem);
        }
        self.agenda
            .schedule(at, Phase::Command, 0, 0, Action::Apply(command))
            .ok_or(Error::SequenceExhausted)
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

    fn advance(&mut self, target: SimTime, mut emit: impl FnMut(SimTime, Event)) {
        while let Some((at, _, action)) = self.agenda.pop_due(target) {
            self.now = at;
            match action {
                Action::Apply(Command::SetEnabled(id, enabled)) => {
                    if let Some(system) = self.systems.get_mut(&id)
                        && system.enabled != enabled
                    {
                        system.enabled = enabled;
                        emit(at, Event::EnabledChanged(id, enabled));
                    }
                }
                Action::Update(id) => {
                    if let Some(system) = self.systems.get(&id) {
                        if system.enabled {
                            emit(at, Event::Tick(id));
                        }
                        // Au-delà de la dernière date représentable, il n'y a plus de réveil.
                        if let Some(next) = at.checked_add(system.period)
                            && self
                                .agenda
                                .schedule(next, Phase::System, 0, id.0, Action::Update(id))
                                .is_none()
                        {
                            emit(at, Event::ScheduleExhausted(id));
                        }
                    }
                }
            }
        }
        self.now = target;
    }
}

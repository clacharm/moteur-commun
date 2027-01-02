//! Temps entier et agenda indépendant des domaines de simulation.

mod random;

pub use random::Random;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU64,
};

/// Date simulée en nanosecondes depuis l'origine du scénario.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SimTime(pub u64);

/// Intervalle simulé strictement positif, en nanosecondes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimDuration(NonZeroU64);

impl SimDuration {
    /// Refuse une période nulle, qui pourrait bloquer l'agenda.
    pub fn from_nanos(value: u64) -> Option<Self> {
        NonZeroU64::new(value).map(Self)
    }

    /// Convertit sans arrondi et refuse un dépassement.
    pub fn from_secs(value: u64) -> Option<Self> {
        Self::from_nanos(value.checked_mul(1_000_000_000)?)
    }

    /// Nombre exact de nanosecondes.
    pub fn nanos(self) -> u64 {
        self.0.get()
    }
}

impl SimTime {
    /// Calcule une échéance dans l'horizon représentable.
    pub fn checked_add(self, duration: SimDuration) -> Option<Self> {
        self.0.checked_add(duration.nanos()).map(Self)
    }
}

/// Ordre de traitement à date égale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Libération des engagements arrivés à terme.
    Completion,
    /// Demandes externes, dans l'ordre de réception.
    Command,
    /// Calculs périodiques.
    System,
    /// Engagement de nouveaux travaux.
    Start,
}

/// Numéro unique attribué par un agenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Sequence(u64);

impl Sequence {
    /// Numéro d'ordre, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Place d'une action dans l'agenda. L'ordre est celui des champs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    /// Date de l'action.
    pub at: SimTime,
    /// Étape à cette date.
    pub phase: Phase,
    /// Rang dans l'étape, le plus petit d'abord.
    pub priority: u32,
    /// Identifiant de l'objet concerné.
    pub id: u64,
    /// Numéro attribué par l'agenda.
    pub sequence: Sequence,
}

/// Agenda ordonné. Le pilote contrôle les dates admissibles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheduler<T> {
    pending: BTreeMap<Key, T>,
    next: u64,
}

impl<T> Default for Scheduler<T> {
    fn default() -> Self {
        Self {
            pending: BTreeMap::new(),
            next: 0,
        }
    }
}

impl<T> Scheduler<T> {
    /// Programme une action. Les commandes ignorent priorité et identifiant.
    /// Retourne None si tous les numéros disponibles ont été attribués.
    pub fn schedule(
        &mut self,
        at: SimTime,
        phase: Phase,
        priority: u32,
        id: u64,
        action: T,
    ) -> Option<Sequence> {
        let sequence = Sequence(self.next);
        self.next = self.next.checked_add(1)?;
        let (priority, id) = if phase == Phase::Command {
            (0, 0)
        } else {
            (priority, id)
        };
        self.pending.insert(
            Key {
                at,
                phase,
                priority,
                id,
                sequence,
            },
            action,
        );
        Some(sequence)
    }

    /// Reconstruit un agenda sauvegardé. Retourne None si un numéro est en double
    /// ou n'a pas encore été attribué.
    pub fn restore(next: u64, entries: impl IntoIterator<Item = (Key, T)>) -> Option<Self> {
        let (mut pending, mut seen) = (BTreeMap::new(), BTreeSet::new());
        for (key, action) in entries {
            if key.sequence.0 >= next || !seen.insert(key.sequence) {
                return None;
            }
            pending.insert(key, action);
        }
        Some(Self { pending, next })
    }

    /// Actions en attente, dans l'ordre de leur exécution.
    pub fn entries(&self) -> impl Iterator<Item = (&Key, &T)> {
        self.pending.iter()
    }

    /// Accès aux valeurs transportées, sans changer leur place.
    pub fn actions_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.pending.values_mut()
    }

    /// Prochain numéro à attribuer. À `u64::MAX`, l'agenda n'accepte plus rien.
    pub fn next_sequence(&self) -> u64 {
        self.next
    }

    /// Date de la première action.
    pub fn next_date(&self) -> Option<SimTime> {
        self.pending.first_key_value().map(|(key, _)| key.at)
    }

    /// Retire la première action si elle est due, borne incluse.
    pub fn pop_due(&mut self, target: SimTime) -> Option<(SimTime, Sequence, T)> {
        if self.pending.first_key_value()?.0.at > target {
            return None;
        }
        let (key, action) = self.pending.pop_first()?;
        Some((key.at, key.sequence, action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_time() {
        assert_eq!(SimDuration::from_secs(0), None);
        assert_eq!(SimDuration::from_secs(u64::MAX), None);
        let second = SimDuration::from_secs(1).unwrap();
        assert_eq!(SimTime(0).checked_add(second), Some(SimTime(1_000_000_000)));
        assert_eq!(SimTime(u64::MAX).checked_add(second), None);
    }

    #[test]
    fn exhausted_sequence_does_not_replace_pending_work() {
        let mut queue = Scheduler {
            next: u64::MAX - 1,
            ..Scheduler::default()
        };
        assert!(queue.schedule(SimTime(0), Phase::System, 0, 0, 1).is_some());
        assert!(queue.schedule(SimTime(0), Phase::System, 0, 0, 2).is_none());
        assert_eq!(queue.pop_due(SimTime(0)).unwrap().2, 1);
    }

    #[test]
    fn restored_agenda_is_identical_or_refused() {
        let mut queue = Scheduler::default();
        queue.schedule(SimTime(5), Phase::System, 1, 2, 'a').unwrap();
        queue.schedule(SimTime(3), Phase::Command, 9, 9, 'b').unwrap();
        let entries: Vec<_> = queue.entries().map(|(key, action)| (*key, *action)).collect();
        assert_eq!(entries[0].1, 'b');
        assert_eq!(Scheduler::restore(2, entries.clone()), Some(queue));
        assert_eq!(Scheduler::restore(1, entries.clone()), None);
        let twice = [
            entries[0],
            (
                Key {
                    at: SimTime(9),
                    ..entries[0].0
                },
                'c',
            ),
        ];
        assert_eq!(Scheduler::restore(2, twice), None);
    }

    #[test]
    fn simultaneous_actions_follow_phase_priority_id_and_sequence() {
        use Phase::*;
        let mut queue = Scheduler::default();
        for (phase, priority, id, value) in [
            (Start, 0, 0, 7),
            (System, 1, 1, 6),
            (Command, 9, 9, 2),
            (Command, 0, 0, 3),
            (Completion, 0, 2, 1),
            (System, 0, 3, 5),
            (System, 0, 2, 4),
        ] {
            queue.schedule(SimTime(10), phase, priority, id, value).unwrap();
        }
        assert!(queue.pop_due(SimTime(9)).is_none());
        let values: Vec<_> = std::iter::from_fn(|| queue.pop_due(SimTime(10)))
            .map(|entry| entry.2)
            .collect();
        assert_eq!(values, [1, 2, 3, 4, 5, 6, 7]);
    }
}

//! Ce que chacun sait : des faits exacts à leur date d'émission, reçus plus tard.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sim_core::SimTime;
use sim_industry::{Blocked, MachineId, Status};
use sim_resources::{InventoryId, ResourceId};

use crate::market::{MarketId, MarketView, Prices};

/// Celui qui sait quelque chose : un joueur, un capitaine, un contremaître. Un
/// identifiant n'est jamais réutilisé.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObserverId(u64);

impl ObserverId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Ce qui peut être observé.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Subject {
    /// Un marché : son stock, sa caisse et ses prix.
    Market(MarketId),
    /// Une ressource dans un lieu.
    Stock {
        /// Lieu.
        place: InventoryId,
        /// Ressource.
        resource: ResourceId,
    },
    /// Une machine.
    Machine(MachineId),
}

/// Faits exacts à la date d'émission.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Facts {
    /// État d'un marché.
    Market(MarketView),
    /// État d'un stock.
    Stock {
        /// Quantité présente.
        total: u64,
        /// Quantité non réservée.
        free: u64,
        /// Place restante.
        room: u64,
    },
    /// Ce que faisait une machine.
    Machine(Status),
}

/// Observation reçue par un observateur.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// Destinataire.
    pub observer: ObserverId,
    /// Sujet.
    pub subject: Subject,
    /// Date d'émission : les faits étaient exacts à cette date.
    pub sent: SimTime,
    /// Date de réception.
    pub received: SimTime,
    /// Faits.
    pub facts: Facts,
}

/// Observation et ce qui ne sert qu'aux estimations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Message {
    /// Ordre d'émission : le plus grand est le plus récent.
    number: u64,
    pub(crate) observation: Observation,
    /// Barèmes d'un marché à la date d'émission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) prices: Option<Prices>,
}

/// Observateurs, dernières observations reçues et messages en route.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Image", into = "Image")]
pub(crate) struct Knowledge {
    observers: u64,
    next_number: u64,
    known: BTreeMap<(ObserverId, Subject), Message>,
    transit: BTreeMap<(SimTime, u64), Message>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Image {
    observers: u64,
    next_number: u64,
    known: Vec<Message>,
    transit: Vec<Message>,
}

impl From<Knowledge> for Image {
    fn from(knowledge: Knowledge) -> Self {
        Self {
            observers: knowledge.observers,
            next_number: knowledge.next_number,
            known: knowledge.known.into_values().collect(),
            transit: knowledge.transit.into_values().collect(),
        }
    }
}

impl TryFrom<Image> for Knowledge {
    type Error = &'static str;

    fn try_from(image: Image) -> Result<Self, &'static str> {
        let (known, transit) = (image.known.len(), image.transit.len());
        let knowledge = Self {
            observers: image.observers,
            next_number: image.next_number,
            known: image.known.into_iter().map(by_subject).collect(),
            transit: image.transit.into_iter().map(by_date).collect(),
        };
        let valid = |message: &Message| {
            let Observation {
                observer,
                subject,
                sent,
                received,
                facts,
            } = message.observation;
            let matching = match (subject, facts, &message.prices) {
                (Subject::Market(_), Facts::Market(view), Some(prices)) => view.is_consistent(prices),
                (Subject::Stock { .. }, Facts::Stock { total, free, .. }, None) => free <= total,
                (Subject::Machine(_), Facts::Machine(_), None) => true,
                _ => false,
            };
            matching && observer.0 < image.observers && message.number < image.next_number && sent <= received
        };
        if knowledge.known.len() == known
            && knowledge.transit.len() == transit
            && knowledge.messages().all(valid)
        {
            Ok(knowledge)
        } else {
            Err("an observation is not consistent")
        }
    }
}

fn by_subject(message: Message) -> ((ObserverId, Subject), Message) {
    (
        (message.observation.observer, message.observation.subject),
        message,
    )
}

fn by_date(message: Message) -> ((SimTime, u64), Message) {
    ((message.observation.received, message.number), message)
}

impl Knowledge {
    pub(crate) fn is_empty(&self) -> bool {
        self.observers == 0
    }

    pub(crate) fn add(&mut self) -> ObserverId {
        // Une unité par appel : 64 bits suffisent toujours.
        let id = ObserverId(self.observers);
        self.observers += 1;
        id
    }

    pub(crate) fn contains(&self, id: ObserverId) -> bool {
        id.0 < self.observers
    }

    fn messages(&self) -> impl Iterator<Item = &Message> {
        self.known.values().chain(self.transit.values())
    }

    /// Vérifie les dates et les sujets d'une sauvegarde.
    pub(crate) fn fits(&self, now: SimTime, exists: impl Fn(Subject) -> bool) -> bool {
        self.messages()
            .all(|message| message.observation.sent <= now && exists(message.observation.subject))
            && self
                .known
                .values()
                .all(|message| message.observation.received <= now)
            && self.next_date().is_none_or(|next| next > now)
    }

    /// Envoie une observation. Une observation sur place est reçue aussitôt, et rendue
    /// comme par [`Knowledge::receive`].
    pub(crate) fn send(
        &mut self,
        observation: Observation,
        prices: Option<Prices>,
    ) -> Option<(Observation, bool)> {
        let message = Message {
            number: self.next_number,
            observation,
            prices,
        };
        self.next_number += 1;
        if observation.received == observation.sent {
            return Some(self.learn(message));
        }
        self.transit.extend([by_date(message)]);
        None
    }

    pub(crate) fn next_date(&self) -> Option<SimTime> {
        self.transit.keys().next().map(|&(at, _)| at)
    }

    /// Reçoit le premier message échu. Le booléen dit si c'est le plus récent sur son sujet.
    pub(crate) fn receive(&mut self, now: SimTime) -> Option<(Observation, bool)> {
        let first = self.transit.first_entry().filter(|entry| entry.key().0 <= now)?;
        let message = first.remove();
        Some(self.learn(message))
    }

    fn learn(&mut self, message: Message) -> (Observation, bool) {
        let observation = message.observation;
        let (key, message) = by_subject(message);
        let latest = self
            .known
            .get(&key)
            .is_none_or(|known| known.number < message.number);
        if latest {
            self.known.insert(key, message);
        }
        (observation, latest)
    }

    pub(crate) fn known(&self, observer: ObserverId, subject: Subject) -> Option<&Message> {
        self.known.get(&(observer, subject))
    }

    pub(crate) fn of(&self, observer: ObserverId) -> impl Iterator<Item = &Observation> {
        self.known
            .iter()
            .filter(move |((owner, _), _)| *owner == observer)
            .map(|(_, message)| &message.observation)
    }

    pub(crate) fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        let known = std::mem::take(&mut self.known).into_values();
        let mut known: Vec<_> = known.collect();
        for message in known.iter_mut().chain(self.transit.values_mut()) {
            let observation = &mut message.observation;
            observation.subject.visit_resources(visit);
            if let Facts::Machine(Status::Blocked(Blocked::Stores(refusal))) = &mut observation.facts {
                refusal.visit_resources(visit);
            }
        }
        self.known = known.into_iter().map(by_subject).collect();
    }
}

impl Subject {
    /// Présente la ressource citée, pour la lire ou la renuméroter.
    pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        if let Self::Stock { resource, .. } = self {
            visit(resource);
        }
    }
}

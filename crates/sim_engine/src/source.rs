//! Arrivages : du stock livré à des dates tirées au hasard, mais rejouables.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sim_core::{Random, SimDuration, SimTime};
use sim_resources::{InventoryId, Line, ResourceId, Stores};

use crate::{Error, Event};

/// Source d'arrivages. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceId(u64);

impl SourceId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Lot possible d'un arrivage.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lot {
    /// Ressource livrée.
    pub resource: ResourceId,
    /// Plus petite quantité, en unités de stock.
    pub least: u64,
    /// Plus grande quantité, incluse.
    pub most: u64,
    /// Chances de ce lot, par rapport au total des poids.
    pub weight: u32,
}

/// Description d'une source d'arrivages. Chaque arrivage livre un seul lot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Hasard propre à cette source : aucune autre ne change ses tirages.
    pub random: Random,
    /// Plus court délai entre deux arrivages, ou avant le premier.
    pub shortest: SimDuration,
    /// Plus long délai, inclus.
    pub longest: SimDuration,
    /// Lieu de livraison, où chaque ressource des lots doit être ouverte.
    pub to: InventoryId,
    /// Lots possibles.
    pub lots: Vec<Lot>,
}

/// État d'une source.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct SourceState {
    /// Faux : ses arrivages sont annulés à leur date.
    pub enabled: bool,
    /// Date du prochain arrivage. `None` : au-delà des limites du calcul.
    pub next: Option<SimTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    enabled: bool,
    next: Option<SimTime>,
    source: Source,
}

impl Entry {
    fn plan(&mut self, now: SimTime) {
        let Source {
            random,
            shortest,
            longest,
            ..
        } = &mut self.source;
        let delay = random.between(shortest.nanos(), longest.nanos());
        self.next = SimDuration::from_nanos(delay).and_then(|delay| now.checked_add(delay));
    }

    /// Choisit un lot et sa quantité.
    fn draw(&mut self) -> Option<Line> {
        let Source { random, to, lots, .. } = &mut self.source;
        let total: u64 = lots.iter().map(|lot| u64::from(lot.weight)).sum();
        let mut rank = random.between(1, total);
        let lot = lots.iter().find(|lot| {
            let weight = u64::from(lot.weight);
            let found = rank <= weight;
            rank = rank.saturating_sub(weight);
            found
        })?;
        Some(Line::new(*to, lot.resource, random.between(lot.least, lot.most)))
    }
}

/// Toutes les sources, avec leur prochain arrivage.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Entry>", into = "Vec<Entry>")]
pub(crate) struct Sources {
    entries: Vec<Entry>,
    upcoming: BTreeSet<(SimTime, SourceId)>,
}

impl From<Sources> for Vec<Entry> {
    fn from(sources: Sources) -> Self {
        sources.entries
    }
}

impl TryFrom<Vec<Entry>> for Sources {
    type Error = &'static str;

    fn try_from(entries: Vec<Entry>) -> Result<Self, &'static str> {
        if !entries.iter().all(|entry| is_valid(&entry.source)) {
            return Err("the description of a source is not consistent");
        }
        let dates = (0..).map(SourceId).zip(&entries);
        let upcoming = dates.filter_map(|(id, entry)| Some((entry.next?, id))).collect();
        Ok(Self { entries, upcoming })
    }
}

fn is_valid(source: &Source) -> bool {
    source.shortest.nanos() <= source.longest.nanos()
        && source.lots.iter().all(|lot| lot.least <= lot.most)
        && source.lots.iter().any(|lot| lot.weight > 0)
}

impl Sources {
    pub(crate) fn add(&mut self, now: SimTime, source: Source, stores: &Stores) -> Result<SourceId, Error> {
        if !is_valid(&source) {
            return Err(Error::InvalidSource);
        }
        let stored = |lot: &Lot| stores.balance(source.to, lot.resource).is_some();
        if !source.lots.iter().all(stored) {
            return Err(Error::UnknownStock);
        }
        // Un identifiant par source en mémoire : 64 bits suffisent toujours.
        let id = SourceId(self.entries.len() as u64);
        let mut entry = Entry {
            enabled: true,
            next: None,
            source,
        };
        entry.plan(now);
        self.upcoming.extend(entry.next.map(|next| (next, id)));
        self.entries.push(entry);
        Ok(id)
    }

    pub(crate) fn state(&self, id: SourceId) -> Option<SourceState> {
        let entry = self.entries.get(usize::try_from(id.0).ok()?)?;
        Some(SourceState {
            enabled: entry.enabled,
            next: entry.next,
        })
    }

    /// Indique si l'état a changé.
    pub(crate) fn set_enabled(&mut self, id: SourceId, enabled: bool) -> bool {
        let entry = usize::try_from(id.0)
            .ok()
            .and_then(|index| self.entries.get_mut(index));
        entry.is_some_and(|entry| std::mem::replace(&mut entry.enabled, enabled) != enabled)
    }

    pub(crate) fn next_date(&self) -> Option<SimTime> {
        self.upcoming.first().map(|&(at, _)| at)
    }

    /// Livre le premier arrivage échu et prévoit le suivant. Une source arrêtée fait
    /// les mêmes tirages, sans rien livrer. Le premier `None` : plus rien n'est dû.
    pub(crate) fn deliver(&mut self, now: SimTime, stores: &mut Stores) -> Option<Option<Event>> {
        let &(at, id) = self.upcoming.first().filter(|(at, _)| *at <= now)?;
        self.upcoming.remove(&(at, id));
        let entry = self.entries.get_mut(usize::try_from(id.0).ok()?)?;
        let line = entry.draw();
        entry.plan(at);
        self.upcoming.extend(entry.next.map(|next| (next, id)));
        Some(line.filter(|_| entry.enabled).map(|line| {
            let delivered = stores.deliver(line);
            Event::Arrived {
                source: id,
                resource: line.resource,
                delivered,
                lost: line.amount - delivered,
            }
        }))
    }

    pub(crate) fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        for lot in self.entries.iter_mut().flat_map(|entry| &mut entry.source.lots) {
            visit(&mut lot.resource);
        }
    }
}

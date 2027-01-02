//! Batteries : une réserve d'énergie pour une machine ou un groupe.

use serde::{Deserialize, Serialize};
use sim_core::{SimDuration, SimTime};
use sim_units::{Energy, Power};

/// Batterie. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BatteryId(pub(crate) u64);

impl BatteryId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Description d'une nouvelle batterie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Battery {
    /// Énergie maximale.
    pub capacity: Energy,
    /// Énergie présente au départ, ramenée à la capacité si elle la dépasse.
    pub charge: Energy,
    /// Puissance de recharge. Nulle : la batterie n'est pas branchée.
    pub recharge: Power,
}

/// État d'une batterie à une date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryState {
    /// Énergie maximale.
    pub capacity: Energy,
    /// Énergie présente.
    pub charge: Energy,
    /// Part de la charge promise aux cycles en cours.
    pub reserved: Energy,
    /// Puissance de recharge demandée.
    pub recharge: Power,
    /// Puissance réellement reçue. Une batterie pleine ne prend que ce qu'elle fournit,
    /// et une batterie branchée sur l'alimentation commune ce qui reste à son rang.
    pub received: Power,
    /// Puissance fournie aux cycles en cours.
    pub drawn: Power,
    /// Rang de la recharge dans l'alimentation commune. `None` : elle a sa propre source.
    pub priority: Option<u32>,
}

impl BatteryState {
    /// Énergie disponible pour de nouveaux cycles.
    pub fn free(&self) -> Energy {
        self.charge.checked_sub(self.reserved).unwrap_or_default()
    }

    /// Temps avant une batterie vide, si aucun débit ne change. `None` : déjà vide, ou
    /// elle ne baisse pas. En pratique, les machines s'arrêtent avant.
    pub fn time_to_empty(&self) -> Option<SimDuration> {
        self.drawn.checked_sub(self.received)?.time_for(self.charge)
    }

    /// Temps avant une batterie pleine, si aucun débit ne change. `None` : déjà pleine,
    /// ou elle ne monte pas.
    pub fn time_to_full(&self) -> Option<SimDuration> {
        let missing = self.capacity.checked_sub(self.charge)?;
        self.received.checked_sub(self.drawn)?.time_for(missing)
    }
}

/// Batterie au dernier changement de débit. Entre deux changements, la charge suit
/// une droite, coupée à la capacité : elle se calcule à toute date, sans cumul d'arrondis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) since: SimTime,
    pub(crate) state: BatteryState,
    /// Énergie prise à l'alimentation commune depuis le branchement.
    pub(crate) taken: Energy,
}

impl Cell {
    pub(crate) fn new(now: SimTime, battery: Battery) -> Self {
        let Battery {
            capacity,
            charge,
            recharge,
        } = battery;
        Self {
            since: now,
            state: BatteryState {
                capacity,
                charge: charge.min(capacity),
                reserved: Energy::default(),
                recharge,
                received: recharge,
                drawn: Power::default(),
                priority: None,
            },
            taken: Energy::default(),
        }
    }

    /// La même batterie à une date plus tardive, sans changement de débit entre les deux.
    pub(crate) fn at(mut self, now: SimTime) -> Self {
        let elapsed = now.0.checked_sub(self.since.0).and_then(SimDuration::from_nanos);
        let Some(elapsed) = elapsed else {
            return self;
        };
        let (supplied, drawn) = (
            self.state.received.during(elapsed),
            self.state.drawn.during(elapsed),
        );
        let state = &mut self.state;
        let before = state.charge;
        state.charge = match supplied.checked_sub(drawn) {
            Some(gain) => state
                .charge
                .checked_add(gain)
                .map_or(state.capacity, |charge| charge.min(state.capacity)),
            None => drawn
                .checked_sub(supplied)
                .and_then(|loss| state.charge.checked_sub(loss))
                .unwrap_or_default(),
        };
        state.reserved = state.reserved.checked_sub(drawn).unwrap_or_default();
        if state.priority.is_some() {
            // Ce qui est entré : la charge gagnée et ce que les cycles ont pris.
            let entered = state
                .charge
                .checked_add(drawn)
                .and_then(|total| total.checked_sub(before));
            let taken = entered.and_then(|entered| self.taken.checked_add(entered));
            self.taken = taken.unwrap_or(self.taken);
        }
        self.since = now;
        self
    }

    /// État lu de l'extérieur, à la date de cette valeur.
    pub(crate) fn read(&self) -> BatteryState {
        BatteryState {
            received: self.state.received.min(self.useful()),
            ..self.state
        }
    }

    /// Puissance que la batterie peut prendre : une batterie pleine compense seulement
    /// ce qu'elle fournit.
    pub(crate) fn useful(&self) -> Power {
        if self.state.charge == self.state.capacity {
            self.state.recharge.min(self.state.drawn)
        } else {
            self.state.recharge
        }
    }

    /// Date où la batterie sera pleine, si aucun débit ne change. `None` si elle l'est déjà.
    pub(crate) fn full_at(&self) -> Option<SimTime> {
        self.since.checked_add(self.state.time_to_full()?)
    }

    /// Prochaine date où la charge passe sous un seuil ou le rejoint, si aucun débit ne
    /// change. `None` si cela n'arrive pas.
    pub(crate) fn crossing(&self, level: Energy) -> Option<SimTime> {
        let BatteryState {
            capacity,
            charge,
            received,
            drawn,
            ..
        } = self.state;
        if charge < level {
            let missing = level.checked_sub(charge).filter(|_| level <= capacity)?;
            let delay = received.checked_sub(drawn)?.time_for(missing)?;
            return self.since.checked_add(delay);
        }
        if level == Energy::default() {
            return None;
        }
        let spare = charge.checked_sub(level)?.picojoules();
        let loss = drawn.checked_sub(received)?.milliwatts();
        // À cette date la charge vaut au moins le seuil : elle est dessous une nanoseconde après.
        let delay = spare.checked_div(loss.into())?.checked_add(1)?;
        self.since.0.checked_add(u64::try_from(delay).ok()?).map(SimTime)
    }

    /// Change la capacité à la date de cette valeur. Elle contient au moins l'énergie
    /// promise aux cycles en cours ; la charge en trop est perdue.
    pub(crate) fn resize(mut self, capacity: Energy) -> Self {
        let state = &mut self.state;
        state.capacity = capacity.max(state.reserved);
        state.charge = state.charge.min(state.capacity);
        self
    }

    /// Promet l'énergie d'un cycle qui commence à la date de cette valeur.
    pub(crate) fn start(mut self, power: Power, energy: Energy) -> Option<Self> {
        self.state.drawn = self.state.drawn.checked_add(power)?;
        self.state.reserved = self.state.reserved.checked_add(energy)?;
        Some(self)
    }

    /// Un cycle se termine à la date de cette valeur.
    pub(crate) fn stop(mut self, power: Power) -> Self {
        self.state.drawn = self.state.drawn.checked_sub(power).unwrap_or_default();
        self
    }

    /// Première date où cette énergie sera disponible, si aucun débit ne change.
    pub(crate) fn ready_at(&self, needed: Energy) -> Option<SimTime> {
        let BatteryState {
            capacity,
            charge,
            reserved,
            received,
            ..
        } = self.state;
        if needed > capacity {
            return None;
        }
        // Disponible à t : le plus petit de charge + ce qui entre et de capacité + débit·t,
        // moins ce qui est promis.
        let goal = needed.checked_add(reserved)?;
        let wait = |have: Energy, power: Power| match goal.checked_sub(have) {
            Some(missing) if missing > Energy::default() => power.time_for(missing).map(SimDuration::nanos),
            _ => Some(0),
        };
        let delay = wait(charge, received)?.max(wait(capacity, self.state.drawn)?);
        self.since.0.checked_add(delay).map(SimTime)
    }
}

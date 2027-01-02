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
    /// Rang de la recharge dans l'alimentation commune. `None` : elle a sa propre source.
    pub priority: Option<u32>,
}

impl BatteryState {
    /// Énergie disponible pour de nouveaux cycles.
    pub fn free(&self) -> Energy {
        self.charge.checked_sub(self.reserved).unwrap_or_default()
    }
}

/// Batterie au dernier changement de débit. Entre deux changements, la charge suit
/// une droite, coupée à la capacité : elle se calcule à toute date, sans cumul d'arrondis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) since: SimTime,
    pub(crate) state: BatteryState,
    /// Puissance prise par les cycles en cours.
    pub(crate) draw: Power,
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
                priority: None,
            },
            draw: Power::default(),
            taken: Energy::default(),
        }
    }

    /// La même batterie à une date plus tardive, sans changement de débit entre les deux.
    pub(crate) fn at(mut self, now: SimTime) -> Self {
        let elapsed = now.0.checked_sub(self.since.0).and_then(SimDuration::from_nanos);
        let Some(elapsed) = elapsed else {
            return self;
        };
        let (supplied, drawn) = (self.state.received.during(elapsed), self.draw.during(elapsed));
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
            self.state.recharge.min(self.draw)
        } else {
            self.state.recharge
        }
    }

    /// Date où la batterie sera pleine, si aucun débit ne change. `None` si elle l'est déjà.
    pub(crate) fn full_at(&self) -> Option<SimTime> {
        let missing = self.state.capacity.checked_sub(self.state.charge)?;
        let delay = self.state.received.checked_sub(self.draw)?.time_for(missing)?;
        self.since.checked_add(delay)
    }

    /// Promet l'énergie d'un cycle qui commence à la date de cette valeur.
    pub(crate) fn start(mut self, power: Power, energy: Energy) -> Option<Self> {
        self.draw = self.draw.checked_add(power)?;
        self.state.reserved = self.state.reserved.checked_add(energy)?;
        Some(self)
    }

    /// Un cycle se termine à la date de cette valeur.
    pub(crate) fn stop(mut self, power: Power) -> Self {
        self.draw = self.draw.checked_sub(power).unwrap_or_default();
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
        let delay = wait(charge, received)?.max(wait(capacity, self.draw)?);
        self.since.0.checked_add(delay).map(SimTime)
    }
}

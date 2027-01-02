//! Seuils surveillés et jauges, pour prévenir ou informer sans rien changer au monde.

use std::num::NonZeroU128;

use serde::{Deserialize, Serialize};
use sim_industry::{BatteryId, Factory};
use sim_resources::{Balance, InventoryId, ResourceId, Stores};
use sim_units::Energy;

use crate::{SimDuration, SimTime};

/// Seuil surveillé. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AlarmId(u64);

impl AlarmId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Niveau à surveiller. Le niveau est bas sous le seuil, et ne l'est plus dès qu'il
/// l'atteint. Un seuil nul ne signale donc jamais rien.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Alarm {
    /// Quantité présente d'une ressource dans un lieu, réservations comprises.
    Stock {
        /// Lieu surveillé.
        place: InventoryId,
        /// Ressource surveillée.
        resource: ResourceId,
        /// Seuil, en unités de stock.
        below: u64,
    },
    /// Charge d'une batterie, réservations comprises.
    Battery {
        /// Batterie surveillée.
        battery: BatteryId,
        /// Seuil.
        below: Energy,
    },
}

impl Alarm {
    /// Présente chaque ressource citée, pour la lire ou la renuméroter.
    pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        if let Self::Stock { resource, .. } = self {
            visit(resource);
        }
    }

    /// `None` : le lieu n'accepte pas cette ressource, ou la batterie est inconnue.
    fn is_low(&self, now: SimTime, stores: &Stores, factory: &Factory) -> Option<bool> {
        match *self {
            Self::Stock {
                place,
                resource,
                below,
            } => Some(stores.balance(place, resource)?.total < below),
            Self::Battery { battery, below } => Some(factory.battery(now, battery)?.charge < below),
        }
    }

    /// Prochain passage du seuil, si aucun débit ne change. Un stock ne bouge qu'aux
    /// dates déjà prévues par les machines et les commandes.
    fn next(&self, now: SimTime, factory: &Factory) -> Option<SimTime> {
        match *self {
            Self::Stock { .. } => None,
            Self::Battery { battery, below } => factory.next_crossing(now, battery, below),
        }
    }
}

/// Seuil et dernier état signalé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlarmState {
    /// Niveau surveillé.
    pub alarm: Alarm,
    /// Le niveau est sous le seuil.
    pub low: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Alarms {
    /// Prochaine date où une batterie passe un seuil. Calculée à la fin de chaque examen.
    next: Option<SimTime>,
    list: Vec<AlarmState>,
}

impl Alarms {
    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// `None` : le sujet est inconnu.
    pub(crate) fn add(
        &mut self,
        alarm: Alarm,
        now: SimTime,
        stores: &Stores,
        factory: &Factory,
    ) -> Option<AlarmId> {
        let low = alarm.is_low(now, stores, factory)?;
        // Un identifiant par seuil en mémoire : 64 bits suffisent toujours.
        let id = AlarmId(self.list.len() as u64);
        self.list.push(AlarmState { alarm, low });
        Some(id)
    }

    /// Le dernier état signalé reste : le prochain examen signale un écart.
    pub(crate) fn set(&mut self, id: AlarmId, alarm: Alarm) -> Option<bool> {
        let state = self.list.get_mut(usize::try_from(id.0).ok()?)?;
        Some(std::mem::replace(&mut state.alarm, alarm) != alarm)
    }

    pub(crate) fn state(&self, id: AlarmId) -> Option<AlarmState> {
        self.list.get(usize::try_from(id.0).ok()?).copied()
    }

    pub(crate) fn next_date(&self) -> Option<SimTime> {
        self.next
    }

    /// Signale chaque niveau qui a passé son seuil, et prévoit le prochain passage.
    pub(crate) fn review(
        &mut self,
        now: SimTime,
        stores: &Stores,
        factory: &Factory,
        mut signal: impl FnMut(AlarmId, bool),
    ) {
        for (id, state) in (0..).map(AlarmId).zip(&mut self.list) {
            let low = state.alarm.is_low(now, stores, factory).unwrap_or(state.low);
            if std::mem::replace(&mut state.low, low) != low {
                signal(id, low);
            }
        }
        self.next = self.planned(now, factory);
    }

    fn planned(&self, now: SimTime, factory: &Factory) -> Option<SimTime> {
        self.list
            .iter()
            .filter_map(|state| state.alarm.next(now, factory))
            .min()
    }

    /// Cohérence d'une image lue. `settled` : aucun examen n'est en attente, l'état
    /// signalé et la prochaine date doivent donc être justes.
    pub(crate) fn fits(&self, now: SimTime, stores: &Stores, factory: &Factory, settled: bool) -> bool {
        self.next.is_none_or(|next| now < next)
            && (!settled || self.next == self.planned(now, factory))
            && self.list.iter().all(|state| {
                state
                    .alarm
                    .is_low(now, stores, factory)
                    .is_some_and(|low| !settled || low == state.low)
            })
    }

    pub(crate) fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        for state in &mut self.list {
            state.alarm.visit_resources(visit);
        }
    }
}

/// Jauge d'un stock à la date courante. Les débits étalent sur sa durée ce que prend ou
/// rend chaque cycle en cours : ce sont des **estimations**, car un stock change
/// seulement à la fin d'un cycle. Transferts, arrivages et échanges n'y comptent pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockGauge {
    /// Quantités présentes, réservées et attendues, exactes.
    pub balance: Balance,
    /// Nombre d'unités qui entreraient encore, selon la place commune du lieu aussi.
    pub room: u64,
    /// Débit entrant, en milliardièmes d'unité par seconde.
    pub entering: u128,
    /// Débit sortant, en milliardièmes d'unité par seconde.
    pub leaving: u128,
}

impl StockGauge {
    /// Temps estimé avant un stock vide. `None` : déjà vide, ou il ne baisse pas.
    pub fn time_to_empty(&self) -> Option<SimDuration> {
        delay(self.balance.total, self.leaving.checked_sub(self.entering)?)
    }

    /// Temps estimé avant un stock plein. `None` : déjà plein, ou il ne monte pas.
    pub fn time_to_full(&self) -> Option<SimDuration> {
        // La place des produits attendus est déjà retirée, mais pas encore remplie.
        let missing = self.room.saturating_add(self.balance.promised);
        delay(missing, self.entering.checked_sub(self.leaving)?)
    }
}

fn delay(units: u64, rate: u128) -> Option<SimDuration> {
    // Milliardièmes d'unité et nanosecondes : le produit tient sur 128 bits.
    let scaled = u128::from(units) * 1_000_000_000_000_000_000;
    let nanos = scaled.div_ceil(NonZeroU128::new(rate)?.get());
    SimDuration::from_nanos(u64::try_from(nanos).ok()?)
}

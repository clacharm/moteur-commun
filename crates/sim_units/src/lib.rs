//! Grandeurs physiques entières, sans arrondi caché.
//!
//! Une puissance pendant une durée donne une énergie exacte :
//!
//! ```
//! use sim_core::SimDuration;
//! use sim_units::{Energy, Power};
//! let cycle = SimDuration::from_secs(10).unwrap();
//! let machine = Power::from_watts(1_000).unwrap();
//! assert_eq!(machine.during(cycle), Energy::from_joules(10_000));
//! ```
//!
//! Le compilateur refuse de mélanger deux grandeurs :
//!
//! ```compile_fail,E0308
//! use sim_units::{Energy, Mass};
//! let total = Energy::from_joules(1).checked_add(Mass::from_grams(1).unwrap());
//! ```

use serde::{Deserialize, Serialize};
use sim_core::SimDuration;

const PICOJOULES: u128 = 1_000_000_000_000;

/// Masse en milligrammes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Mass(u64);

/// Puissance en milliwatts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Power(u64);

/// Énergie en picojoules : un milliwatt pendant une nanoseconde.
/// Aucune fraction de joule n'est perdue entre deux relevés.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Energy(u128);

impl Mass {
    /// Masse exacte en milligrammes.
    pub const fn from_milligrams(value: u64) -> Self {
        Self(value)
    }

    /// Refuse un dépassement.
    pub fn from_grams(value: u64) -> Option<Self> {
        value.checked_mul(1_000).map(Self)
    }

    /// Refuse un dépassement.
    pub fn from_kilograms(value: u64) -> Option<Self> {
        value.checked_mul(1_000_000).map(Self)
    }

    /// Nombre exact de milligrammes.
    pub const fn milligrams(self) -> u64 {
        self.0
    }

    /// Somme, sans dépassement.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// Différence, refusée si elle est négative.
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }

    /// Nombre de quanta contenus dans cette masse. Refuse un quantum nul et
    /// une masse qui demanderait un arrondi.
    pub fn in_quanta(self, quantum: Self) -> Option<u64> {
        (self.0.checked_rem(quantum.0)? == 0).then(|| self.0 / quantum.0)
    }
}

impl Power {
    /// Puissance exacte en milliwatts.
    pub const fn from_milliwatts(value: u64) -> Self {
        Self(value)
    }

    /// Refuse un dépassement.
    pub fn from_watts(value: u64) -> Option<Self> {
        value.checked_mul(1_000).map(Self)
    }

    /// Nombre exact de milliwatts.
    pub const fn milliwatts(self) -> u64 {
        self.0
    }

    /// Somme, sans dépassement.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// Différence, refusée si elle est négative.
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }

    /// Énergie fournie pendant une durée. Le produit de deux `u64` tient toujours sur 128 bits.
    pub fn during(self, duration: SimDuration) -> Energy {
        Energy(u128::from(self.0) * u128::from(duration.nanos()))
    }

    /// Plus petite durée qui fournit au moins cette énergie. Renvoie `None` si la
    /// puissance ou l'énergie est nulle, ou si la durée dépasse les limites du calcul.
    pub fn time_for(self, energy: Energy) -> Option<SimDuration> {
        let rest = energy.0.checked_rem(u128::from(self.0))?;
        let nanos = energy.0 / u128::from(self.0) + u128::from(rest > 0);
        SimDuration::from_nanos(u64::try_from(nanos).ok()?)
    }
}

impl Energy {
    /// Énergie en joules entiers.
    pub fn from_joules(value: u64) -> Self {
        Self(u128::from(value) * PICOJOULES)
    }

    /// Énergie exacte en picojoules.
    pub const fn from_picojoules(value: u128) -> Self {
        Self(value)
    }

    /// Nombre exact de picojoules.
    pub const fn picojoules(self) -> u128 {
        self.0
    }

    /// Joules entiers et reste en picojoules.
    pub fn joules(self) -> (u128, u128) {
        (self.0 / PICOJOULES, self.0 % PICOJOULES)
    }

    /// Somme, sans dépassement.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// Différence, refusée si elle est négative.
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_is_exact_when_time_is_split() {
        let power = Power::from_milliwatts(333);
        let whole = power.during(SimDuration::from_nanos(1_000_000_007).unwrap());
        let parts = [1, 6, 1_000_000_000]
            .map(|nanos| power.during(SimDuration::from_nanos(nanos).unwrap()))
            .into_iter()
            .try_fold(Energy::default(), Energy::checked_add);
        assert_eq!(parts, Some(whole));
        assert_eq!(whole.joules(), (0, 333_000_002_331));
        let widest = Power::from_milliwatts(u64::MAX).during(SimDuration::from_nanos(u64::MAX).unwrap());
        assert!(widest.checked_add(widest).is_none());
    }

    #[test]
    fn the_time_to_supply_an_energy_is_rounded_up() {
        let power = Power::from_milliwatts(3);
        let nanos = |energy| power.time_for(energy).map(SimDuration::nanos);
        assert_eq!(
            [6, 7, 9].map(|value| nanos(Energy(value))),
            [Some(2), Some(3), Some(3)]
        );
        assert_eq!(nanos(Energy::default()), None);
        assert_eq!(nanos(Energy(u128::MAX)), None);
        assert_eq!(Power::default().time_for(Energy(1)), None);
    }

    #[test]
    fn quanta_never_round() {
        let quantum = Mass::from_grams(500).unwrap();
        assert_eq!(Mass::from_kilograms(6).unwrap().in_quanta(quantum), Some(12));
        assert_eq!(Mass::from_grams(750).unwrap().in_quanta(quantum), None);
        assert_eq!(Mass::from_grams(750).unwrap().in_quanta(Mass::default()), None);
        assert_eq!(Mass::default().in_quanta(quantum), Some(0));
    }

    #[test]
    fn overflow_and_negative_results_are_refused() {
        assert_eq!(Mass::from_grams(u64::MAX), None);
        assert_eq!(Mass::from_kilograms(u64::MAX), None);
        assert_eq!(Power::from_watts(u64::MAX), None);
        let (light, heavy) = (Mass::from_milligrams(1), Mass::from_milligrams(3));
        assert_eq!(light.checked_sub(heavy), None);
        assert_eq!(heavy.checked_sub(light).map(Mass::milligrams), Some(2));
        assert_eq!(heavy.checked_add(Mass::from_milligrams(u64::MAX)), None);
        let (weak, strong) = (Power::from_milliwatts(1), Power::from_milliwatts(3));
        assert_eq!(weak.checked_sub(strong), None);
        assert_eq!(weak.checked_add(strong).map(Power::milliwatts), Some(4));
        assert_eq!(Energy::default().checked_sub(Energy::from_joules(1)), None);
    }
}

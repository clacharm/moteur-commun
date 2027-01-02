//! Hasard rejouable.

use serde::{Deserialize, Serialize};

/// Suite de nombres au hasard, entièrement fixée par sa graine. Une copie ou une
/// sauvegarde continue exactement la même suite, sur toutes les machines.
///
/// Donner une suite à chaque usage : un tirage de plus ici ne change alors rien
/// ailleurs. [`Random::named`] tire une suite par nom depuis une graine commune.
///
/// Convient à un jeu ou à une simulation, pas à un secret : la suite se devine.
///
/// ```
/// use sim_core::Random;
/// let mut dice = Random::named(42, "dice");
/// let roll = dice.between(1, 6);
/// assert!((1..=6).contains(&roll));
/// assert_eq!(Random::named(42, "dice").between(1, 6), roll);
/// ```
// SplitMix64. Changer cet algorithme changerait toutes les parties enregistrées.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Random(u64);

impl Random {
    /// Commence la suite d'une graine.
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Commence une suite propre à un nom. Deux noms donnent deux suites sans lien
    /// visible, même avec la même graine.
    pub fn named(seed: u64, name: &str) -> Self {
        let mut random = Self(seed);
        for byte in name.bytes() {
            random.0 = random.next_number() ^ u64::from(byte);
        }
        Self(random.next_number())
    }

    /// Nombre suivant, sur toute l'étendue des 64 bits.
    pub fn next_number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// Nombre entre deux bornes incluses, toutes les valeurs ayant la même chance.
    /// Les bornes peuvent être données dans n'importe quel ordre.
    pub fn between(&mut self, first: u64, second: u64) -> u64 {
        let (low, high) = (first.min(second), first.max(second));
        let Some(count) = (high - low).checked_add(1) else {
            return self.next_number();
        };
        // Les dernières valeurs, en trop pour un partage égal, sont tirées à nouveau.
        let excess = (u64::MAX % count + 1) % count;
        loop {
            let number = self.next_number();
            if number <= u64::MAX - excess {
                return low + number % count;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valeurs publiées de `SplitMix64` : elles ne doivent jamais changer.
    #[test]
    fn the_sequence_is_fixed() {
        let mut random = Random::new(0);
        let numbers = [(); 3].map(|()| random.next_number());
        assert_eq!(
            numbers,
            [
                0xE220_A839_7B1D_CDAF,
                0x6E78_9E6A_A1B9_65F4,
                0x06C4_5D18_8009_454F
            ]
        );
    }

    #[test]
    fn bounds_are_reached_and_fairly_shared() {
        let mut random = Random::new(7);
        let mut counts = [0_u32; 6];
        for _ in 0..60_000 {
            counts[random.between(6, 1) as usize - 1] += 1;
        }
        // Écart-type d'environ 91 : cette marge en vaut plus de cinq.
        assert!(
            counts.iter().all(|count| count.abs_diff(10_000) < 500),
            "{counts:?}"
        );
        assert_eq!(random.between(5, 5), 5);
        let before = random.clone().next_number();
        assert_eq!(random.between(0, u64::MAX), before);
        assert!(random.between(1, u64::MAX) >= 1);
    }

    #[test]
    fn names_give_separate_sequences() {
        let first = |name| Random::named(1, name).next_number();
        let all = [first(""), first("a"), first("b"), first("ab"), first("ba")];
        for (index, number) in all.iter().enumerate() {
            assert!(!all[..index].contains(number));
        }
        assert_ne!(first("a"), Random::named(2, "a").next_number());
    }
}

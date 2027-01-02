//! Circuits thermiques : la chaleur des machines, évacuée par paliers.

use serde::{Deserialize, Serialize};
use sim_core::SimTime;
use sim_units::{Energy, Power};

/// Circuit thermique. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CircuitId(pub(crate) u64);

impl CircuitId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Palier de refroidissement : puissance évacuée à partir d'une chaleur présente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoolingStep {
    /// Chaleur à partir de laquelle ce palier s'applique.
    pub from: Energy,
    /// Puissance évacuée.
    pub power: Power,
}

/// Description d'un nouveau circuit. La chaleur est comptée au-dessus d'un état froid
/// choisi par l'application, qui la convertit en température.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Circuit {
    /// Chaleur présente au départ.
    pub heat: Energy,
    /// Chaleur versée par autre chose que les machines.
    pub load: Power,
    /// Paliers, par chaleur croissante. Un palier n'évacue jamais moins que le
    /// précédent. Sous le premier, rien n'est évacué.
    pub cooling: Vec<CoolingStep>,
    /// Chaleur dont le dépassement est signalé. `None` : aucun signal.
    pub alert: Option<Energy>,
}

/// Lien entre une machine et son circuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeatLink {
    /// Circuit qui reçoit la chaleur des cycles.
    pub circuit: CircuitId,
    /// Chaleur du circuit au-dessus de laquelle la machine ne commence plus de cycle.
    /// `None` : elle ne s'arrête jamais pour cette raison.
    pub limit: Option<Energy>,
}

/// État d'un circuit à une date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CircuitState {
    /// Chaleur présente.
    pub heat: Energy,
    /// Chaleur versée par autre chose que les machines.
    pub load: Power,
    /// Chaleur versée par les cycles en cours.
    pub produced: Power,
    /// Puissance évacuée. À l'équilibre entre deux paliers, ce que le circuit reçoit.
    pub evacuated: Power,
    /// Chaleur dont le dépassement est signalé.
    pub alert: Option<Energy>,
}

impl CircuitState {
    /// La chaleur dépasse le seuil d'alerte.
    pub fn is_hot(&self) -> bool {
        self.alert.is_some_and(|alert| self.heat > alert)
    }
}

/// Vérifie l'ordre des paliers : chaleurs croissantes, puissances jamais décroissantes.
pub fn is_cooling(steps: &[CoolingStep]) -> bool {
    steps
        .windows(2)
        .all(|pair| pair[0].from < pair[1].from && pair[0].power <= pair[1].power)
}

/// Circuit au dernier changement de débit.
///
/// À chaque nanoseconde, la chaleur gagne ce qui entre et perd ce qu'évacue son
/// palier, sans franchir la chaleur d'équilibre. Le calcul saute d'un palier à
/// l'autre et donne le même résultat : il ne dépend pas des dates de lecture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tank {
    pub(crate) since: SimTime,
    pub(crate) circuit: Circuit,
    pub(crate) produced: Power,
}

/// Variation régulière de la chaleur, jusqu'au changement de palier.
struct Slope {
    rising: bool,
    /// Picojoules par nanoseconde.
    rate: u128,
    /// Nanosecondes avant de quitter le palier. `None` : jamais.
    steps: Option<u128>,
    /// Chaleur que cette variation ne franchit pas.
    balance: Option<u128>,
}

impl Slope {
    fn after(&self, heat: u128, steps: u128) -> u128 {
        let change = self.rate.saturating_mul(steps);
        if self.rising {
            heat.saturating_add(change).min(self.balance.unwrap_or(u128::MAX))
        } else {
            heat.saturating_sub(change).max(self.balance.unwrap_or(0))
        }
    }
}

impl Tank {
    fn input(&self) -> u128 {
        u128::from(self.circuit.load.milliwatts()) + u128::from(self.produced.milliwatts())
    }

    /// Puissance du palier, et rang du suivant.
    fn step(&self, heat: u128) -> (u128, usize) {
        let steps = &self.circuit.cooling;
        let next = steps.partition_point(|step| step.from.picojoules() <= heat);
        let power = next
            .checked_sub(1)
            .map_or(0, |index| steps[index].power.milliwatts());
        (u128::from(power), next)
    }

    /// Variation à partir d'une chaleur. `None` : elle ne change plus.
    fn slope(&self, heat: u128) -> Option<Slope> {
        let input = self.input();
        // Première chaleur où tout ce qui entre peut être évacué.
        let balance = if input == 0 {
            Some(0)
        } else {
            let mut steps = self.circuit.cooling.iter();
            steps
                .find(|step| u128::from(step.power.milliwatts()) >= input)
                .map(|step| step.from.picojoules())
        };
        let (power, next) = self.step(heat);
        if balance == Some(heat) || power == input {
            return None;
        }
        let rising = input > power;
        let rate = input.abs_diff(power);
        let bound = |index: usize| self.circuit.cooling.get(index).map(|step| step.from.picojoules());
        let steps = if rising {
            bound(next).map(|top| (top - heat).div_ceil(rate))
        } else {
            let bottom = next.checked_sub(1).and_then(bound).unwrap_or(0);
            Some((heat - bottom) / rate + 1)
        };
        Some(Slope {
            rising,
            rate,
            steps,
            balance,
        })
    }

    pub(crate) fn heat_at(&self, now: SimTime) -> Energy {
        let mut heat = self.circuit.heat.picojoules();
        let mut left = u128::from(now.0.saturating_sub(self.since.0));
        while left > 0
            && let Some(slope) = self.slope(heat)
        {
            let steps = slope.steps.map_or(left, |steps| steps.min(left));
            heat = slope.after(heat, steps);
            left -= steps;
        }
        Energy::from_picojoules(heat)
    }

    /// Première date où la chaleur passe au-dessus d'un seuil, ou n'est plus au-dessus,
    /// si aucun débit ne change.
    pub(crate) fn crossing(&self, limit: Energy, above: bool) -> Option<SimTime> {
        let limit = limit.picojoules();
        let mut heat = self.circuit.heat.picojoules();
        let mut elapsed = 0_u128;
        while (heat > limit) != above {
            let slope = self.slope(heat).filter(|slope| slope.rising == above)?;
            let needed = if above {
                (limit - heat) / slope.rate + 1
            } else {
                (heat - limit).div_ceil(slope.rate)
            };
            let steps = slope.steps.map_or(needed, |steps| steps.min(needed));
            heat = slope.after(heat, steps);
            elapsed = elapsed.checked_add(steps)?;
        }
        let elapsed = u64::try_from(elapsed).ok()?;
        self.since.0.checked_add(elapsed).map(SimTime)
    }

    /// Prochain passage du seuil d'alerte, dans un sens ou dans l'autre.
    pub(crate) fn turn(&self) -> Option<SimTime> {
        let alert = self.circuit.alert?;
        self.crossing(alert, self.circuit.heat <= alert)
    }

    pub(crate) fn state(&self, now: SimTime) -> CircuitState {
        let heat = self.heat_at(now);
        let (power, _) = self.step(heat.picojoules());
        let evacuated = if self.slope(heat.picojoules()).is_none() {
            self.input()
        } else {
            power
        };
        CircuitState {
            heat,
            load: self.circuit.load,
            produced: self.produced,
            evacuated: Power::from_milliwatts(u64::try_from(evacuated).unwrap_or(u64::MAX)),
            alert: self.circuit.alert,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tank(heat: u128, load: u64, cooling: &[(u128, u64)]) -> Tank {
        let cooling = cooling.iter().map(|&(from, power)| CoolingStep {
            from: Energy::from_picojoules(from),
            power: Power::from_milliwatts(power),
        });
        Tank {
            since: SimTime(5),
            circuit: Circuit {
                heat: Energy::from_picojoules(heat),
                load: Power::from_milliwatts(load),
                cooling: cooling.collect(),
                alert: None,
            },
            produced: Power::default(),
        }
    }

    /// La définition, appliquée nanoseconde par nanoseconde.
    fn slow(tank: &Tank, heat: u128) -> u128 {
        let input = tank.input();
        let power = tank.step(heat).0;
        let balance = if input == 0 {
            Some(0)
        } else {
            let found = tank
                .circuit
                .cooling
                .iter()
                .find(|step| u128::from(step.power.milliwatts()) >= input);
            found.map(|step| step.from.picojoules())
        };
        let next = (heat + input).saturating_sub(power);
        match balance {
            Some(balance) if heat == balance => heat,
            Some(balance) if heat < balance => next.min(balance),
            Some(balance) => next.max(balance),
            None => next,
        }
    }

    #[test]
    fn jumps_give_the_same_heat_as_single_nanoseconds() {
        let tables: [&[(u128, u64)]; 6] = [
            &[],
            &[(0, 4)],
            &[(10, 3), (20, 9)],
            &[(10, 3), (11, 5), (12, 9)],
            &[(0, 2), (30, 2), (31, 50)],
            &[(7, 0), (50, 6)],
        ];
        for cooling in tables {
            for load in [0, 1, 2, 3, 4, 5, 8, 9, 70] {
                for start in [0, 1, 9, 10, 11, 29, 30, 64] {
                    let tank = tank(start, load, cooling);
                    let mut heat = start;
                    let limit = Energy::from_picojoules(20);
                    let above = start <= 20;
                    let mut crossed = None;
                    for elapsed in 0..80 {
                        let now = SimTime(5 + elapsed);
                        assert_eq!(
                            tank.heat_at(now).picojoules(),
                            heat,
                            "{cooling:?} {load} {start} {elapsed}"
                        );
                        if (heat > 20) == above {
                            crossed = crossed.or(Some(now));
                        }
                        // Repartir de cette date ne change rien.
                        let mut moved = tank.clone();
                        moved.since = now;
                        moved.circuit.heat = Energy::from_picojoules(heat);
                        let end = SimTime(200);
                        assert_eq!(moved.heat_at(end), tank.heat_at(end));
                        heat = slow(&tank, heat);
                    }
                    assert_eq!(tank.crossing(limit, above), crossed, "{cooling:?} {load} {start}");
                }
            }
        }
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let mut hot = tank(u128::MAX - 3, u64::MAX, &[]);
        hot.produced = Power::from_milliwatts(u64::MAX);
        assert_eq!(hot.heat_at(SimTime(u64::MAX)).picojoules(), u128::MAX);
        let cold = tank(0, 1, &[]);
        assert_eq!(cold.crossing(Energy::from_picojoules(u128::MAX - 1), true), None);
    }

    #[test]
    fn steps_must_be_in_order() {
        let steps = |values| tank(0, 0, values).circuit.cooling;
        assert!(is_cooling(&[]));
        assert!(is_cooling(&steps(&[(0, 1), (1, 1), (2, 5)])));
        assert!(!is_cooling(&steps(&[(1, 1), (1, 2)])));
        assert!(!is_cooling(&steps(&[(1, 3), (2, 2)])));
    }
}

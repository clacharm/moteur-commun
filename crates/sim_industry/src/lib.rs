//! Recettes, machines et cycles de fabrication.
//!
//! [`Factory`] ne connaît pas l'horloge : `sim_engine` lui donne la date. Les
//! machines sont toujours examinées dans l'ordre de leur création.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::{SimDuration, SimTime};
use sim_resources::{InventoryId, Line, Refusal, ReservationId, ResourceId, Stores};
use sim_units::{Energy, Power};

/// Fichiers de langue des causes d'arrêt, à joindre à ceux de l'application.
pub const LOCALES: &[&str] = &[
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

/// Transformation d'entrées en sorties. Les quantités sont en unités de stock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// Ressources consommées à la fin du cycle, réservées dès son début.
    pub inputs: Vec<(ResourceId, u64)>,
    /// Ressources produites à la fin du cycle.
    pub outputs: Vec<(ResourceId, u64)>,
    /// Durée d'un cycle.
    pub duration: SimDuration,
    /// Puissance prise pendant tout le cycle.
    pub power: Power,
}

/// Machine. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MachineId(u64);

/// Ce que fait une machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// En attente d'un prochain examen.
    Ready,
    /// Cycle en cours.
    Running {
        /// Date de début.
        since: SimTime,
        /// Date de fin.
        until: SimTime,
    },
    /// Le prochain cycle ne peut pas commencer.
    Blocked(Blocked),
    /// Tous les cycles demandés sont faits.
    Done,
    /// Arrêtée par une commande. Le cycle en cours se termine d'abord.
    Stopped,
}

/// Cause d'arrêt. Le premier manque est signalé : stock, place, puissance, énergie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    /// Une entrée ou une place manque.
    Stores(Refusal),
    /// La puissance disponible est insuffisante.
    Power {
        /// Puissance de la recette.
        needed: Power,
        /// Puissance libre.
        free: Power,
    },
    /// L'énergie restante ne suffit pas pour un cycle entier.
    Energy {
        /// Énergie d'un cycle.
        needed: Energy,
        /// Énergie encore non engagée.
        left: Energy,
    },
    /// La fin du cycle dépasserait les limites du calcul.
    Overflow,
}

impl Blocked {
    /// Clé du texte à afficher, présente dans [`LOCALES`] ou `sim_resources::LOCALES`.
    pub fn key(&self) -> &'static str {
        match self {
            Self::Stores(refusal) => refusal.key(),
            Self::Power { .. } => "industry.blocked.power",
            Self::Energy { .. } => "industry.blocked.energy",
            Self::Overflow => "industry.blocked.overflow",
        }
    }
}

/// Changement d'état d'une machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Un cycle a commencé.
    Started(MachineId),
    /// La machine ne peut pas commencer. Signalé une fois par cause.
    Blocked(MachineId, Blocked),
}

#[derive(Debug, Clone)]
struct Machine {
    recipe: Recipe,
    inputs: Vec<Line>,
    outputs: Vec<Line>,
    enabled: bool,
    /// Cycles encore à commencer. `None` : sans fin.
    remaining: Option<u64>,
    job: Option<Job>,
    blocked: Option<Blocked>,
}

#[derive(Debug, Clone, Copy)]
struct Job {
    since: SimTime,
    until: SimTime,
    reservation: ReservationId,
}

/// Toutes les machines, avec une alimentation commune.
#[derive(Debug, Default, Clone)]
pub struct Factory {
    machines: BTreeMap<MachineId, Machine>,
    finishes: BTreeSet<(SimTime, MachineId)>,
    power_limit: Option<Power>,
    power_used: Power,
    energy_budget: Option<Energy>,
    /// Énergie des cycles terminés, puis des cycles terminés ou en cours.
    energy_done: Energy,
    energy_committed: Energy,
}

impl Factory {
    /// Ajoute une machine en service, qui prend ses entrées et range ses sorties
    /// dans les lieux indiqués.
    pub fn add_machine(&mut self, recipe: Recipe, from: InventoryId, to: InventoryId) -> MachineId {
        let lines = |place, amounts: &[(ResourceId, u64)]| {
            amounts
                .iter()
                .map(|&(resource, amount)| Line::new(place, resource, amount))
                .collect()
        };
        // Un identifiant par machine en mémoire : 64 bits suffisent toujours.
        let id = MachineId(self.machines.len() as u64);
        let (inputs, outputs) = (lines(from, &recipe.inputs), lines(to, &recipe.outputs));
        self.machines.insert(
            id,
            Machine {
                recipe,
                inputs,
                outputs,
                enabled: true,
                remaining: None,
                job: None,
                blocked: None,
            },
        );
        id
    }

    /// Fixe la puissance disponible. `None` : sans limite. Une baisse n'interrompt
    /// aucun cycle, elle empêche les prochains départs.
    pub fn set_power_limit(&mut self, limit: Option<Power>) {
        self.power_limit = limit;
    }

    /// Fixe l'énergie totale utilisable depuis le début. `None` : sans limite.
    pub fn set_energy_budget(&mut self, budget: Option<Energy>) {
        self.energy_budget = budget;
    }

    /// Met en service ou arrête. Renvoie `None` si la machine est inconnue, sinon
    /// indique si son état a changé.
    pub fn set_enabled(&mut self, id: MachineId, enabled: bool) -> Option<bool> {
        let machine = self.machines.get_mut(&id)?;
        let changed = machine.enabled != enabled;
        machine.enabled = enabled;
        if changed {
            machine.blocked = None;
        }
        Some(changed)
    }

    /// Fixe le nombre de cycles encore à commencer. `None` : sans fin. Le cycle en
    /// cours n'est pas compté. Renvoie `false` si la machine est inconnue.
    pub fn set_cycles(&mut self, id: MachineId, cycles: Option<u64>) -> bool {
        let Some(machine) = self.machines.get_mut(&id) else {
            return false;
        };
        machine.remaining = cycles;
        machine.blocked = None;
        true
    }

    /// Lit l'état d'une machine.
    pub fn status(&self, id: MachineId) -> Option<Status> {
        let machine = self.machines.get(&id)?;
        Some(match (machine.job, machine.enabled, machine.blocked) {
            (Some(Job { since, until, .. }), ..) => Status::Running { since, until },
            (None, false, _) => Status::Stopped,
            _ if machine.remaining == Some(0) => Status::Done,
            (None, true, Some(blocked)) => Status::Blocked(blocked),
            (None, true, None) => Status::Ready,
        })
    }

    /// Puissance prise par les cycles en cours.
    pub fn power_used(&self) -> Power {
        self.power_used
    }

    /// Énergie consommée jusqu'à une date, cycles en cours compris.
    pub fn energy_used(&self, now: SimTime) -> Energy {
        self.machines
            .values()
            .filter_map(|machine| {
                let elapsed = now.0.checked_sub(machine.job?.since.0)?;
                Some(machine.recipe.power.during(SimDuration::from_nanos(elapsed)?))
            })
            .try_fold(self.energy_done, Energy::checked_add)
            // Toujours inférieur à l'énergie engagée, qui est vérifiée au départ.
            .unwrap_or(self.energy_committed)
    }

    /// Date de la prochaine fin de cycle.
    pub fn next_finish(&self) -> Option<SimTime> {
        self.finishes.first().map(|&(at, _)| at)
    }

    /// Termine les cycles échus et range leurs produits, dans l'ordre des dates
    /// puis des machines.
    pub fn finish_due(&mut self, now: SimTime, stores: &mut Stores) -> Vec<MachineId> {
        let mut finished = Vec::new();
        while let Some(&(at, id)) = self.finishes.first().filter(|(at, _)| *at <= now) {
            self.finishes.remove(&(at, id));
            let Some(machine) = self.machines.get_mut(&id) else {
                continue;
            };
            let Some(job) = machine.job.take() else {
                continue;
            };
            let recipe = &machine.recipe;
            self.power_used = self.power_used.checked_sub(recipe.power).unwrap_or_default();
            self.energy_done = self
                .energy_done
                .checked_add(recipe.power.during(recipe.duration))
                .unwrap_or(self.energy_committed);
            // L'engagement appartient à cette machine et ne se clôt qu'ici.
            let closed = stores.complete(job.reservation);
            debug_assert!(closed.is_ok(), "{closed:?}");
            finished.push(id);
        }
        finished
    }

    /// Démarre chaque machine en service qui dispose de tout.
    pub fn start_ready(&mut self, now: SimTime, stores: &mut Stores) -> Vec<Change> {
        let mut changes = Vec::new();
        for (&id, machine) in &mut self.machines {
            if machine.job.is_some() || !machine.enabled || machine.remaining == Some(0) {
                continue;
            }
            let recipe = &machine.recipe;
            let supply = Supply {
                power_free: self
                    .power_limit
                    .map(|limit| limit.checked_sub(self.power_used).unwrap_or_default()),
                energy_left: self
                    .energy_budget
                    .map(|budget| budget.checked_sub(self.energy_committed).unwrap_or_default()),
            };
            let energy = recipe.power.during(recipe.duration);
            let plan = supply
                .check(&machine.inputs, &machine.outputs, recipe, stores)
                .and_then(|()| {
                    let until = now.checked_add(recipe.duration).ok_or(Blocked::Overflow)?;
                    let power = self
                        .power_used
                        .checked_add(recipe.power)
                        .ok_or(Blocked::Overflow)?;
                    let committed = self
                        .energy_committed
                        .checked_add(energy)
                        .ok_or(Blocked::Overflow)?;
                    let reservation = stores
                        .reserve(&machine.inputs, &machine.outputs)
                        .map_err(Blocked::Stores)?;
                    Ok((until, power, committed, reservation))
                });
            match plan {
                Ok((until, power, committed, reservation)) => {
                    self.power_used = power;
                    self.energy_committed = committed;
                    machine.remaining = machine.remaining.map(|left| left - 1);
                    machine.blocked = None;
                    machine.job = Some(Job {
                        since: now,
                        until,
                        reservation,
                    });
                    self.finishes.insert((until, id));
                    changes.push(Change::Started(id));
                }
                Err(cause) => {
                    if machine.blocked.map(|known| known.key()) != Some(cause.key()) {
                        changes.push(Change::Blocked(id, cause));
                    }
                    machine.blocked = Some(cause);
                }
            }
        }
        changes
    }
}

struct Supply {
    power_free: Option<Power>,
    energy_left: Option<Energy>,
}

impl Supply {
    fn check(
        &self,
        inputs: &[Line],
        outputs: &[Line],
        recipe: &Recipe,
        stores: &Stores,
    ) -> Result<(), Blocked> {
        stores.check(inputs, outputs).map_err(Blocked::Stores)?;
        if let Some(free) = self.power_free.filter(|free| recipe.power > *free) {
            return Err(Blocked::Power {
                needed: recipe.power,
                free,
            });
        }
        let needed = recipe.power.during(recipe.duration);
        if let Some(left) = self.energy_left.filter(|left| needed > *left) {
            return Err(Blocked::Energy { needed, left });
        }
        Ok(())
    }
}

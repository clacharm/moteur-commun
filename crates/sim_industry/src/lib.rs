//! Recettes, machines et cycles de fabrication.
//!
//! [`Factory`] ne connaît pas l'horloge : `sim_engine` lui donne la date. Les
//! machines sont examinées par priorité, puis dans l'ordre de leur création.

mod battery;

use std::collections::{BTreeMap, BTreeSet};

use battery::Cell;
pub use battery::{Battery, BatteryId, BatteryState};
use serde::{Deserialize, Serialize};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MachineId(u64);

impl MachineId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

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
/// Une machine sur batterie dépend de sa batterie, pas de la puissance ni de l'énergie communes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// La batterie de la machine ne suffit pas pour un cycle entier.
    Battery {
        /// Énergie d'un cycle.
        needed: Energy,
        /// Énergie disponible dans la batterie lors du dernier examen.
        free: Energy,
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
            Self::Battery { .. } => "industry.blocked.battery",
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Machine {
    recipe: Recipe,
    inputs: Vec<Line>,
    outputs: Vec<Line>,
    enabled: bool,
    /// Rang de départ, le plus petit d'abord.
    priority: u32,
    /// Bloquée, garde les entrées déjà libres qu'elle consommera.
    keep_inputs: bool,
    /// Source des prochains cycles. `None` : l'alimentation commune.
    battery: Option<BatteryId>,
    /// Cycles encore à commencer. `None` : sans fin.
    remaining: Option<u64>,
    job: Option<Job>,
    blocked: Option<Blocked>,
}

impl Machine {
    fn is_waiting(&self) -> bool {
        self.job.is_none() && self.enabled && self.remaining != Some(0)
    }

    /// Met de côté les entrées libres que le prochain cycle consommera. Ce qu'il
    /// rend au même lieu, comme un outil, reste disponible : le garder pourrait
    /// empêcher de fabriquer ce que la machine attend.
    fn keep(&self, stores: &Stores, kept: &mut Kept) {
        let returned = group(&self.outputs);
        for (slot, needed) in group(&self.inputs) {
            let consumed = needed.saturating_sub(returned.get(&slot).copied().unwrap_or(0));
            let free = free_beyond(slot, stores, kept);
            if consumed.min(free) > 0 {
                *kept.entry(slot).or_default() += consumed.min(free);
            }
        }
    }
}

/// Quantités mises de côté pendant un examen, par lieu et ressource.
type Kept = BTreeMap<(InventoryId, ResourceId), u64>;

fn group(lines: &[Line]) -> Kept {
    let mut amounts = Kept::new();
    for line in lines {
        let amount = amounts.entry((line.inventory, line.resource)).or_default();
        *amount = amount.saturating_add(line.amount);
    }
    amounts
}

/// Quantité libre que personne n'a mise de côté.
fn free_beyond(slot: (InventoryId, ResourceId), stores: &Stores, kept: &Kept) -> u64 {
    let free = stores.balance(slot.0, slot.1).map_or(0, |balance| balance.free());
    free.saturating_sub(kept.get(&slot).copied().unwrap_or(0))
}

/// Vérifie que des entrées ne touchent pas aux quantités mises de côté.
fn respects(inputs: &[Line], stores: &Stores, kept: &Kept) -> Result<(), Refusal> {
    if kept.is_empty() {
        return Ok(());
    }
    for (slot, needed) in group(inputs) {
        let free = free_beyond(slot, stores, kept);
        if needed > free {
            return Err(Refusal::NotEnoughStock {
                needed: Line::new(slot.0, slot.1, needed),
                free,
            });
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Job {
    since: SimTime,
    until: SimTime,
    reservation: ReservationId,
    /// Source de ce cycle, même si la machine en a changé depuis.
    battery: Option<BatteryId>,
}

/// Forme enregistrée. L'ordre des machines donne leurs identifiants. Puissance
/// prise, énergie engagée et dates de fin sont recalculées à la lecture.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryImage {
    power_limit: Option<Power>,
    energy_budget: Option<Energy>,
    energy_done: Energy,
    // Absents des sauvegardes de version 1 à 5.
    #[serde(default)]
    recharged: Option<SimTime>,
    #[serde(default)]
    batteries: Vec<BatteryImage>,
    machines: Vec<MachineImage>,
}

/// Ce que prennent et réservent les cycles en cours est recalculé à la lecture.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BatteryImage {
    since: SimTime,
    capacity: Energy,
    charge: Energy,
    recharge: Power,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MachineImage {
    duration: SimDuration,
    power: Power,
    enabled: bool,
    // Absente des sauvegardes de version 1.
    #[serde(default)]
    priority: u32,
    // Absente des sauvegardes de version 1 à 3.
    #[serde(default)]
    keep_inputs: bool,
    // Absente des sauvegardes de version 1 à 5.
    #[serde(default)]
    battery: Option<BatteryId>,
    remaining: Option<u64>,
    inputs: Vec<Line>,
    outputs: Vec<Line>,
    job: Option<JobImage>,
    blocked: Option<Blocked>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JobImage {
    since: SimTime,
    reservation: ReservationId,
    #[serde(default)]
    battery: Option<BatteryId>,
}

impl From<Factory> for FactoryImage {
    fn from(factory: Factory) -> Self {
        Self {
            power_limit: factory.power_limit,
            energy_budget: factory.energy_budget,
            energy_done: factory.energy_done,
            recharged: factory.recharged,
            batteries: factory
                .batteries
                .into_iter()
                .map(|cell| BatteryImage {
                    since: cell.since,
                    capacity: cell.state.capacity,
                    charge: cell.state.charge,
                    recharge: cell.state.recharge,
                })
                .collect(),
            machines: factory
                .machines
                .into_values()
                .map(|machine| MachineImage {
                    duration: machine.recipe.duration,
                    power: machine.recipe.power,
                    enabled: machine.enabled,
                    priority: machine.priority,
                    keep_inputs: machine.keep_inputs,
                    battery: machine.battery,
                    remaining: machine.remaining,
                    inputs: machine.inputs,
                    outputs: machine.outputs,
                    job: machine.job.map(|job| JobImage {
                        since: job.since,
                        reservation: job.reservation,
                        battery: job.battery,
                    }),
                    blocked: machine.blocked,
                })
                .collect(),
        }
    }
}

impl TryFrom<FactoryImage> for Factory {
    type Error = &'static str;

    fn try_from(image: FactoryImage) -> Result<Self, &'static str> {
        const TOO_LARGE: &str = "a running cycle exceeds the limits of the simulation";
        const UNKNOWN: &str = "a machine uses an unknown battery";
        let batteries = image.batteries.into_iter().map(|saved| {
            let BatteryImage {
                since,
                capacity,
                charge,
                recharge,
            } = saved;
            let battery = Battery {
                capacity,
                charge,
                recharge,
            };
            (charge <= capacity)
                .then(|| Cell::new(since, battery))
                .ok_or("a battery holds more than its capacity")
        });
        let mut factory = Self {
            power_limit: image.power_limit,
            energy_budget: image.energy_budget,
            energy_done: image.energy_done,
            energy_committed: image.energy_done,
            recharged: image.recharged,
            batteries: batteries.collect::<Result<_, _>>()?,
            ..Self::default()
        };
        for (id, saved) in (0..).map(MachineId).zip(image.machines) {
            if saved
                .battery
                .is_some_and(|battery| factory.cell(battery).is_none())
            {
                return Err(UNKNOWN);
            }
            let amounts = |lines: &[Line]| lines.iter().map(|line| (line.resource, line.amount)).collect();
            let recipe = Recipe {
                inputs: amounts(&saved.inputs),
                outputs: amounts(&saved.outputs),
                duration: saved.duration,
                power: saved.power,
            };
            let mut job = None;
            if let Some(JobImage {
                since,
                reservation,
                battery,
            }) = saved.job
            {
                let until = since.checked_add(recipe.duration).ok_or(TOO_LARGE)?;
                if let Some(battery) = battery {
                    let cell = factory.cell_mut(battery).ok_or(UNKNOWN)?;
                    // Le départ a mis la batterie à jour : elle ne peut pas être plus ancienne.
                    let left = (since <= cell.since)
                        .then(|| until.0.checked_sub(cell.since.0))
                        .flatten()
                        .ok_or("a battery does not match the date of a running cycle")?;
                    let energy = SimDuration::from_nanos(left)
                        .map_or_else(Energy::default, |left| recipe.power.during(left));
                    *cell = cell
                        .start(recipe.power, energy)
                        .filter(|cell| cell.state.reserved <= cell.state.charge)
                        .ok_or("a battery is too low for its running cycles")?;
                } else {
                    factory.power_used = factory.power_used.checked_add(recipe.power).ok_or(TOO_LARGE)?;
                    factory.energy_committed = factory
                        .energy_committed
                        .checked_add(recipe.power.during(recipe.duration))
                        .ok_or(TOO_LARGE)?;
                }
                factory.finishes.insert((until, id));
                job = Some(Job {
                    since,
                    until,
                    reservation,
                    battery,
                });
            }
            factory.machines.insert(
                id,
                Machine {
                    recipe,
                    inputs: saved.inputs,
                    outputs: saved.outputs,
                    enabled: saved.enabled,
                    priority: saved.priority,
                    keep_inputs: saved.keep_inputs,
                    battery: saved.battery,
                    remaining: saved.remaining,
                    job,
                    blocked: saved.blocked,
                },
            );
            factory.update_waiting(id);
        }
        Ok(factory)
    }
}

/// Toutes les machines, avec une alimentation commune et des batteries.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "FactoryImage", into = "FactoryImage")]
pub struct Factory {
    machines: BTreeMap<MachineId, Machine>,
    /// Machines sans cycle en cours qui peuvent encore en commencer un, dans l'ordre
    /// des départs. Les autres ne coûtent rien à l'examen.
    waiting: BTreeSet<(u32, MachineId)>,
    finishes: BTreeSet<(SimTime, MachineId)>,
    power_limit: Option<Power>,
    power_used: Power,
    energy_budget: Option<Energy>,
    /// Énergie des cycles terminés, puis des cycles terminés ou en cours.
    energy_done: Energy,
    energy_committed: Energy,
    batteries: Vec<Cell>,
    /// Prochaine date où une batterie suffira à une machine qui l'attend, calculée à
    /// la fin de chaque examen.
    recharged: Option<SimTime>,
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
        self.waiting.insert((0, id));
        self.machines.insert(
            id,
            Machine {
                recipe,
                inputs,
                outputs,
                enabled: true,
                priority: 0,
                keep_inputs: false,
                battery: None,
                remaining: None,
                job: None,
                blocked: None,
            },
        );
        id
    }

    /// Ajoute une batterie.
    pub fn add_battery(&mut self, now: SimTime, battery: Battery) -> BatteryId {
        // Un identifiant par batterie en mémoire : 64 bits suffisent toujours.
        let id = BatteryId(self.batteries.len() as u64);
        self.batteries.push(Cell::new(now, battery));
        id
    }

    /// Choisit la source des prochains cycles d'une machine : une batterie, ou `None`
    /// pour l'alimentation commune. Le cycle en cours garde la sienne. Renvoie `false`
    /// si la machine ou la batterie est inconnue.
    pub fn set_battery(&mut self, id: MachineId, battery: Option<BatteryId>) -> bool {
        let known = battery.is_none_or(|battery| self.cell(battery).is_some());
        match self.machines.get_mut(&id).filter(|_| known) {
            Some(machine) => {
                machine.battery = battery;
                true
            }
            None => false,
        }
    }

    /// Fixe la puissance de recharge. Renvoie `None` si la batterie est inconnue,
    /// sinon indique si cette puissance a changé.
    pub fn set_recharge(&mut self, now: SimTime, id: BatteryId, power: Power) -> Option<bool> {
        let cell = self.cell_mut(id)?;
        let changed = cell.state.recharge != power;
        if changed {
            *cell = cell.at(now);
            cell.state.recharge = power;
        }
        Some(changed)
    }

    /// Lit une batterie à une date.
    pub fn battery(&self, now: SimTime, id: BatteryId) -> Option<BatteryState> {
        self.cell(id).map(|cell| cell.at(now).state)
    }

    fn cell(&self, id: BatteryId) -> Option<Cell> {
        self.batteries.get(usize::try_from(id.0).ok()?).copied()
    }

    fn cell_mut(&mut self, id: BatteryId) -> Option<&mut Cell> {
        self.batteries.get_mut(usize::try_from(id.0).ok()?)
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
            self.update_waiting(id);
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
        self.update_waiting(id);
        true
    }

    /// Fixe le rang de départ : la plus petite valeur commence d'abord, puis l'ordre
    /// de création départage. Vaut 0 au départ. Le cycle en cours continue. Renvoie
    /// `None` si la machine est inconnue, sinon indique si son rang a changé.
    pub fn set_priority(&mut self, id: MachineId, priority: u32) -> Option<bool> {
        let machine = self.machines.get_mut(&id)?;
        let previous = std::mem::replace(&mut machine.priority, priority);
        self.waiting.remove(&(previous, id));
        self.update_waiting(id);
        Some(previous != priority)
    }

    /// Choisit si une machine bloquée garde les entrées déjà libres qu'elle
    /// consommera. Les machines qui passent après elle ne peuvent pas les prendre.
    /// Faux au départ. Renvoie `None` si la machine est inconnue, sinon indique si
    /// le réglage a changé.
    pub fn set_keep_inputs(&mut self, id: MachineId, keep: bool) -> Option<bool> {
        let machine = self.machines.get_mut(&id)?;
        Some(std::mem::replace(&mut machine.keep_inputs, keep) != keep)
    }

    /// Range une machine parmi celles à examiner, ou l'en retire.
    fn update_waiting(&mut self, id: MachineId) {
        if let Some(machine) = self.machines.get(&id) {
            let place = (machine.priority, id);
            if machine.is_waiting() {
                self.waiting.insert(place);
            } else {
                self.waiting.remove(&place);
            }
        }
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

    /// Puissance prise à l'alimentation commune par les cycles en cours.
    pub fn power_used(&self) -> Power {
        self.power_used
    }

    /// Énergie prise à l'alimentation commune jusqu'à une date, cycles en cours
    /// compris. Les batteries et leur recharge n'y sont pas comptées.
    pub fn energy_used(&self, now: SimTime) -> Energy {
        self.machines
            .values()
            .filter_map(|machine| {
                let job = machine.job.filter(|job| job.battery.is_none())?;
                let elapsed = now.0.checked_sub(job.since.0)?;
                Some(machine.recipe.power.during(SimDuration::from_nanos(elapsed)?))
            })
            .try_fold(self.energy_done, Energy::checked_add)
            // Toujours inférieur à l'énergie engagée, qui est vérifiée au départ.
            .unwrap_or(self.energy_committed)
    }

    /// Vérifie que chaque cycle en cours contient cette date et possède son propre
    /// engagement, et que les batteries sont à jour. Utile après une lecture, quand les stocks viennent d'ailleurs.
    pub fn agrees_with(&self, now: SimTime, stores: &Stores) -> bool {
        let mut seen = BTreeSet::new();
        let batteries = self.batteries.iter().all(|cell| cell.since <= now)
            && self.recharged.is_none_or(|date| now < date);
        batteries
            && self.machines.values().all(|machine| {
                machine.job.is_none_or(|job| {
                    job.since <= now
                        && now < job.until
                        && seen.insert(job.reservation)
                        && stores.holds(job.reservation, &machine.inputs, &machine.outputs)
                })
            })
    }

    /// Présente chaque ressource citée, pour la lire ou la renuméroter.
    pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        for machine in self.machines.values_mut() {
            for line in machine.inputs.iter_mut().chain(&mut machine.outputs) {
                visit(&mut line.resource);
            }
            let recipe = &mut machine.recipe;
            for (resource, _) in recipe.inputs.iter_mut().chain(&mut recipe.outputs) {
                visit(resource);
            }
            if let Some(Blocked::Stores(refusal)) = &mut machine.blocked {
                refusal.visit_resources(visit);
            }
        }
    }

    /// Prochaine date où une batterie suffira à une machine qui l'attend : elle
    /// mérite alors un nouvel examen.
    pub fn next_recharge(&self) -> Option<SimTime> {
        self.recharged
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
            if let Some(battery) = job.battery {
                let index = usize::try_from(battery.0).unwrap_or(usize::MAX);
                if let Some(cell) = self.batteries.get_mut(index) {
                    *cell = cell.at(at).stop(recipe.power);
                }
            } else {
                self.power_used = self.power_used.checked_sub(recipe.power).unwrap_or_default();
                self.energy_done = self
                    .energy_done
                    .checked_add(recipe.power.during(recipe.duration))
                    .unwrap_or(self.energy_committed);
            }
            // L'engagement appartient à cette machine et ne se clôt qu'ici.
            let closed = stores.complete(job.reservation);
            debug_assert!(closed.is_ok(), "{closed:?}");
            if machine.is_waiting() {
                self.waiting.insert((machine.priority, id));
            }
            finished.push(id);
        }
        finished
    }

    /// Démarre chaque machine en service qui dispose de tout, par priorité puis par
    /// ordre de création. Une machine bloquée qui garde ses entrées les met de côté
    /// pour la suite de cet examen : la première servie n'attend donc jamais les suivantes.
    pub fn start_ready(&mut self, now: SimTime, stores: &mut Stores) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut kept = Kept::new();
        self.waiting.retain(|&(_, id)| {
            let Some(machine) = self.machines.get_mut(&id) else {
                return false;
            };
            let recipe = &machine.recipe;
            let mut cell = machine
                .battery
                .and_then(|battery| self.batteries.get_mut(usize::try_from(battery.0).ok()?));
            let supply = match &cell {
                Some(cell) => Supply::Battery(cell.at(now).state.free()),
                None => Supply::Common {
                    power_free: self
                        .power_limit
                        .map(|limit| limit.checked_sub(self.power_used).unwrap_or_default()),
                    energy_left: self
                        .energy_budget
                        .map(|budget| budget.checked_sub(self.energy_committed).unwrap_or_default()),
                },
            };
            let energy = recipe.power.during(recipe.duration);
            let plan = supply
                .check(&machine.inputs, &machine.outputs, recipe, stores, &kept)
                .and_then(|()| {
                    let until = now.checked_add(recipe.duration).ok_or(Blocked::Overflow)?;
                    let source = match &cell {
                        Some(cell) => cell.at(now).start(recipe.power, energy).map(Source::Battery),
                        None => self
                            .power_used
                            .checked_add(recipe.power)
                            .zip(self.energy_committed.checked_add(energy))
                            .map(|(power, committed)| Source::Common(power, committed)),
                    }
                    .ok_or(Blocked::Overflow)?;
                    let reservation = stores
                        .reserve(&machine.inputs, &machine.outputs)
                        .map_err(Blocked::Stores)?;
                    Ok((until, source, reservation))
                });
            match plan {
                Ok((until, source, reservation)) => {
                    match source {
                        Source::Battery(started) => {
                            if let Some(cell) = &mut cell {
                                **cell = started;
                            }
                        }
                        Source::Common(power, committed) => {
                            self.power_used = power;
                            self.energy_committed = committed;
                        }
                    }
                    machine.remaining = machine.remaining.map(|left| left - 1);
                    machine.blocked = None;
                    machine.job = Some(Job {
                        since: now,
                        until,
                        reservation,
                        battery: machine.battery,
                    });
                    self.finishes.insert((until, id));
                    changes.push(Change::Started(id));
                }
                Err(cause) => {
                    if machine.blocked.map(|known| known.key()) != Some(cause.key()) {
                        changes.push(Change::Blocked(id, cause));
                    }
                    machine.blocked = Some(cause);
                    if machine.keep_inputs {
                        machine.keep(stores, &mut kept);
                    }
                }
            }
            machine.is_waiting()
        });
        self.plan_recharge();
        changes
    }

    /// Cherche la première batterie qui suffira à une machine bloquée par elle. Les
    /// débits ne changent pas avant le prochain examen : cette date reste juste.
    fn plan_recharge(&mut self) {
        self.recharged = None;
        if self.batteries.is_empty() {
            return;
        }
        let dates = self.waiting.iter().filter_map(|(_, id)| {
            let machine = self.machines.get(id)?;
            let Some(Blocked::Battery { needed, .. }) = machine.blocked else {
                return None;
            };
            self.cell(machine.battery?)?.ready_at(needed)
        });
        self.recharged = dates.min();
    }
}

/// Ce qui alimente le prochain cycle, et ce qui y reste disponible.
enum Supply {
    Common {
        power_free: Option<Power>,
        energy_left: Option<Energy>,
    },
    Battery(Energy),
}

/// La même source, une fois le cycle commencé.
enum Source {
    Common(Power, Energy),
    Battery(Cell),
}

impl Supply {
    fn check(
        &self,
        inputs: &[Line],
        outputs: &[Line],
        recipe: &Recipe,
        stores: &Stores,
        kept: &Kept,
    ) -> Result<(), Blocked> {
        stores
            .check(inputs, outputs)
            .and_then(|()| respects(inputs, stores, kept))
            .map_err(Blocked::Stores)?;
        let needed = recipe.power.during(recipe.duration);
        match *self {
            Self::Battery(free) if needed > free => Err(Blocked::Battery { needed, free }),
            Self::Common {
                power_free: Some(free),
                ..
            } if recipe.power > free => Err(Blocked::Power {
                needed: recipe.power,
                free,
            }),
            Self::Common {
                energy_left: Some(left),
                ..
            } if needed > left => Err(Blocked::Energy { needed, left }),
            _ => Ok(()),
        }
    }
}

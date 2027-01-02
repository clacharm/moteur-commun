//! Empreinte des événements d'une partie.

use serde::{Deserialize, Serialize};
use sim_engine::{Event, Facts, SimTime, Subject};

/// Événements par groupe. Changer ce nombre change le format des journaux.
const GROUP: u64 = 256;

/// Empreinte prise au dernier événement d'un groupe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mark {
    pub(crate) at: SimTime,
    digest: u64,
}

/// Nombre d'événements et empreinte de toute leur suite.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Trace {
    count: u64,
    digest: u64,
    marks: Vec<Mark>,
}

impl Trace {
    pub(crate) fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// Ajoute chaque événement avant de le transmettre.
    pub(crate) fn watch(&mut self, mut emit: impl FnMut(SimTime, Event)) -> impl FnMut(SimTime, Event) {
        move |at, event| {
            self.add(at, event);
            emit(at, event);
        }
    }

    fn add(&mut self, at: SimTime, event: Event) {
        let (kind, subject, detail) = describe(event);
        for word in [at.0, kind, subject, detail] {
            self.digest = mix(self.digest, word);
        }
        self.count += 1;
        if self.count.is_multiple_of(GROUP) {
            self.marks.push(Mark {
                at,
                digest: self.digest,
            });
        }
    }

    /// Autant d'empreintes que de groupes complets, dans l'ordre des dates.
    pub(crate) fn is_consistent(&self, start: SimTime, end: SimTime) -> bool {
        let dates = self.marks.iter().map(|mark| mark.at);
        self.marks.len() as u64 == self.count / GROUP
            && std::iter::once(start).chain(dates).chain([end]).is_sorted()
    }
}

/// Nature, objet et détail d'un événement. Les ressources n'y figurent que par le
/// motif du refus : leurs identifiants changent quand le catalogue grandit.
fn describe(event: Event) -> (u64, u64, u64) {
    match event {
        Event::EnabledChanged(id, enabled) => (1, id.0, enabled.into()),
        Event::Tick(id) => (2, id.0, 0),
        Event::ScheduleExhausted(id) => (3, id.0, 0),
        Event::Due(id) => (4, id.number(), 0),
        Event::Started(id) => (5, id.number(), 0),
        Event::Finished(id) => (6, id.number(), 0),
        Event::Blocked(id, cause) => (7, id.number(), text(cause.key())),
        Event::MachineChanged(id, enabled) => (8, id.number(), enabled.into()),
        Event::PriorityChanged(id, priority) => (9, id.number(), priority.into()),
        Event::KeepInputsChanged(id, keep) => (10, id.number(), keep.into()),
        Event::CyclesChanged(id, Some(cycles)) => (11, id.number(), cycles),
        Event::CyclesChanged(id, None) => (12, id.number(), 0),
        Event::Transferred(sequence) => (13, sequence.number(), 0),
        Event::Refused(sequence, refusal) => (14, sequence.number(), text(refusal.key())),
        Event::RechargeChanged(id, power) => (15, id.number(), power.milliwatts()),
        Event::MaintenanceStarted(id) => (16, id.number(), 0),
        Event::MaintenanceFinished(id) => (17, id.number(), 0),
        Event::RecipeChanged(id) => (18, id.number(), 0),
        Event::Arrived {
            source,
            delivered,
            lost,
            ..
        } => (19, source.number(), mix(delivered, lost)),
        Event::SourceChanged(id, enabled) => (20, id.number(), enabled.into()),
        Event::Overheated(id) => (21, id.number(), 0),
        Event::Cooled(id) => (22, id.number(), 0),
        Event::HeatLoadChanged(id, power) => (23, id.number(), power.milliwatts()),
        Event::CoolingChanged(id) => (24, id.number(), 0),
        Event::PowerLimitChanged(Some(power)) => (25, 0, power.milliwatts()),
        Event::PowerLimitChanged(None) => (26, 0, 0),
        Event::RechargePriorityChanged(id, Some(priority)) => (27, id.number(), priority.into()),
        Event::RechargePriorityChanged(id, None) => (28, id.number(), 0),
        Event::Traded(sequence, quote) => {
            let reason = quote.shortfall.map_or(0, |shortfall| text(shortfall.key()));
            (29, sequence.number(), mix(mix(quote.amount, quote.total), reason))
        }
        Event::PricesChanged(id) => (30, id.number(), 0),
        // Sans numéro de ressource : il change avec le catalogue.
        Event::Observed { observation, latest } => {
            let facts = match (observation.subject, observation.facts) {
                (Subject::Market(id), Facts::Market(view)) => mix(mix(id.number(), view.stock), view.money),
                (Subject::Machine(id), _) => mix(2, id.number()),
                (_, Facts::Stock { total, free, .. }) => mix(mix(3, total), free),
                _ => 0,
            };
            let detail = mix(mix(observation.sent.0, facts), latest.into());
            (31, observation.observer.number(), detail)
        }
        Event::BatteryChanged(id, Some(battery)) => (32, id.number(), battery.number()),
        Event::BatteryChanged(id, None) => (33, id.number(), 0),
        Event::BatteryCapacityChanged(id, capacity) => {
            let (joules, rest) = capacity.joules();
            (34, id.number(), mix(joules as u64, rest as u64))
        }
        Event::CapacityChanged { capacity, .. } => (35, 0, capacity),
        Event::SpaceChanged(_, capacity) => (36, 0, capacity),
        Event::LevelLow(id, low) => (37, id.number(), low.into()),
        Event::AlarmChanged(id) => (38, id.number(), 0),
    }
}

fn text(text: &str) -> u64 {
    text.bytes().fold(0, |digest, byte| mix(digest, byte.into()))
}

/// Mélange fixe, le même sur toutes les machines. Détecte une erreur, pas une fraude.
fn mix(digest: u64, word: u64) -> u64 {
    let mixed = (digest.rotate_left(5) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed ^ (mixed >> 32)
}

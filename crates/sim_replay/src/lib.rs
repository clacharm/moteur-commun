//! Journal des demandes d'une partie, et rejeu.
//!
//! [`Recorder`] enveloppe une simulation. Il ne laisse passer que les demandes qu'il
//! sait noter : le journal est donc complet. [`Journal::replay`] refait la partie
//! depuis son départ et vérifie que chaque demande reçoit la même réponse.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sim_content::Catalog;
use sim_engine::{AppointmentId, Command, Engine, Error, Event, Sequence, SimTime};
use sim_persistence::Error as FileError;
use sim_resources::ResourceId;

/// Version du format des journaux. Le départ suit le format des sauvegardes.
pub const SCHEMA_VERSION: u64 = 1;

/// Textes de ce module, un fichier par langue, pour `sim_localization`.
pub const LOCALES: &[&str] = &[
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

/// Demande faite au moteur entre deux avances.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// Voir [`Engine::submit`].
    Submit {
        /// Date d'effet demandée.
        at: SimTime,
        /// Commande soumise.
        command: Command,
    },
    /// Voir [`Engine::schedule`].
    Schedule(SimTime),
    /// Voir [`Engine::cancel`].
    Cancel(AppointmentId),
}

/// Réponse immédiate du moteur. Un transfert accepté ici peut encore être refusé à
/// sa date : un événement le dit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// Commande acceptée.
    Submitted(Sequence),
    /// Rendez-vous pris.
    Scheduled(AppointmentId),
    /// Annulation : `false` si le rendez-vous était déjà passé ou annulé.
    Cancelled(bool),
    /// Demande refusée. Rien n'a changé.
    Refused(Error),
}

/// Ligne du journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Date de la simulation quand la demande a été reçue.
    pub received: SimTime,
    /// Demande.
    pub request: Request,
    /// Réponse du moteur.
    pub answer: Answer,
}

/// Première demande qui ne reçoit pas la même réponse qu'à l'origine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Divergence {
    /// Rang de la demande dans [`Journal::entries`].
    pub index: usize,
    /// Date de la simulation à ce moment.
    pub received: SimTime,
    /// Réponse notée dans le journal.
    pub expected: Answer,
    /// Réponse obtenue au rejeu.
    pub found: Answer,
}

impl Divergence {
    /// Clé du texte à afficher à l'utilisateur, présente dans [`LOCALES`].
    pub fn key(&self) -> &'static str {
        "replay.divergence"
    }
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({self:?})", self.key())
    }
}
impl std::error::Error for Divergence {}

/// Départ d'une partie, demandes reçues et date atteinte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    start: Engine,
    entries: Vec<Entry>,
    /// Date de la dernière avance. `None` : la partie n'a pas encore avancé.
    until: Option<SimTime>,
}

#[derive(Deserialize)]
struct Header {
    schema_version: u64,
}

/// La fin est écrite en dernier : son absence révèle un fichier tronqué.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u64,
    until: Option<SimTime>,
    /// Sauvegarde complète du départ.
    start: String,
    /// Ressources citées par les demandes.
    resources: Vec<NamedResource>,
    entries: Vec<Entry>,
    end: End,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedResource {
    id: ResourceId,
    key: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    complete: bool,
}

impl Journal {
    /// Demandes dans l'ordre de leur réception, refus compris.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Dernière date de la partie enregistrée.
    pub fn date(&self) -> SimTime {
        self.until.unwrap_or(self.start.now())
    }

    /// Refait toute la partie et rend la simulation obtenue, en marche. Les
    /// événements sont transmis comme la première fois. Comparer ensuite avec
    /// [`Engine::same_world`].
    ///
    /// # Errors
    /// S'arrête à la première demande qui ne reçoit pas la même réponse : le départ
    /// ou les règles du moteur ont changé.
    pub fn replay(&self, emit: impl FnMut(SimTime, Event)) -> Result<Engine, Divergence> {
        self.replay_until(self.date(), emit)
    }

    /// Refait la partie jusqu'à une date incluse, sans dépasser la fin du journal.
    /// Une date antérieure au départ rend le départ.
    ///
    /// # Errors
    /// Comme [`Journal::replay`].
    pub fn replay_until(
        &self,
        date: SimTime,
        mut emit: impl FnMut(SimTime, Event),
    ) -> Result<Engine, Divergence> {
        let mut engine = self.start.clone();
        // La pause et la vitesse viennent du temps réel : elles ne changent pas le monde.
        engine.resume();
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.received > date {
                break;
            }
            if entry.received > engine.now() {
                advance(&mut engine, entry.received, &mut emit);
            }
            let found = answer(&mut engine, &entry.request);
            if found != entry.answer {
                return Err(Divergence {
                    index,
                    received: entry.received,
                    expected: entry.answer,
                    found,
                });
            }
        }
        // Même sans changer de date, une avance fait démarrer les machines prêtes.
        if let Some(target) = self.until.map(|until| until.min(date))
            && target >= engine.now()
        {
            advance(&mut engine, target, &mut emit);
        }
        Ok(engine)
    }

    /// Transforme le journal en texte TOML, à écrire avec `sim_persistence::write_file`.
    ///
    /// # Errors
    /// Refuse une ressource utilisée mais absente du catalogue.
    pub fn save(&self, catalog: &Catalog) -> Result<String, FileError> {
        let mut used = BTreeSet::new();
        let mut entries = self.entries.clone();
        visit_resources(&mut entries, &mut |resource| {
            used.insert(*resource);
        });
        let resources = used
            .into_iter()
            .map(|id| {
                let key = &catalog.resource(id).ok_or(FileError::UnnamedResource(id))?.key;
                Ok(NamedResource { id, key: key.clone() })
            })
            .collect::<Result<_, FileError>>()?;
        toml::to_string(&Document {
            schema_version: SCHEMA_VERSION,
            until: self.until,
            start: sim_persistence::save(&self.start, catalog, "")?,
            resources,
            entries,
            end: End { complete: true },
        })
        .map_err(|error| FileError::Write(error.to_string()))
    }

    /// Relit un journal et vérifie sa cohérence. Le contenu des réponses n'est
    /// vérifié qu'au rejeu.
    ///
    /// # Errors
    /// Comme `sim_persistence::load`.
    pub fn load(text: &str, catalog: &Catalog) -> Result<Self, FileError> {
        let invalid = |error: toml::de::Error| FileError::Invalid(error.to_string());
        let Header { schema_version } = toml::from_str(text).map_err(invalid)?;
        if schema_version != SCHEMA_VERSION {
            return Err(FileError::Version(schema_version));
        }
        let document: Document = toml::from_str(text).map_err(invalid)?;
        let refuse = |reason: &str| Err(FileError::Invalid(reason.to_owned()));
        if !document.end.complete {
            return refuse("the journal is marked as incomplete");
        }
        let mut table = BTreeMap::new();
        for NamedResource { id, key } in document.resources {
            let Some(found) = catalog.resource_id(&key) else {
                return Err(FileError::UnknownResource(key));
            };
            if table.insert(id, found).is_some() {
                return refuse("a resource is listed twice");
            }
        }
        let mut entries = document.entries;
        let mut complete = true;
        visit_resources(&mut entries, &mut |resource| match table.get(resource) {
            Some(found) => *resource = *found,
            None => complete = false,
        });
        if !complete {
            return refuse("a resource is missing from the list");
        }
        let journal = Self {
            start: sim_persistence::load(&document.start, catalog)?.engine,
            entries,
            until: document.until,
        };
        let dates = std::iter::once(journal.start.now())
            .chain(journal.entries.iter().map(|entry| entry.received))
            .chain([journal.date()]);
        if !dates.is_sorted() {
            return refuse("the dates of the journal are not in order");
        }
        Ok(journal)
    }
}

/// Simulation dont chaque demande est notée. Les événements ne le sont pas : le
/// rejeu les redonne. Le journal grandit à chaque demande, pas avec le temps.
///
/// Préparer le monde avant : stocks, machines et systèmes ne se modifient plus
/// directement ensuite, seulement par des commandes datées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorder {
    engine: Engine,
    journal: Journal,
}

impl Recorder {
    /// Commence un journal à l'état actuel de la simulation.
    pub fn new(engine: Engine) -> Self {
        let journal = Journal {
            start: engine.clone(),
            entries: Vec::new(),
            until: None,
        };
        Self { engine, journal }
    }

    /// Reprend une partie et son journal, chacun relu de son fichier. Renvoie `None`
    /// s'ils ne s'arrêtent pas à la même date. Pour tout vérifier, comparer la
    /// simulation avec celle de [`Journal::replay`].
    pub fn continue_from(engine: Engine, journal: Journal) -> Option<Self> {
        (engine.now() == journal.date()).then_some(Self { engine, journal })
    }

    /// Lit la simulation.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Lit le journal, tenu à jour jusqu'à la date courante.
    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    /// Arrête l'enregistrement et rend la simulation et son journal.
    pub fn into_parts(self) -> (Engine, Journal) {
        (self.engine, self.journal)
    }

    /// Soumet une commande datée. Voir [`Engine::submit`].
    ///
    /// # Errors
    /// Comme [`Engine::submit`]. Le refus est noté aussi.
    pub fn submit(&mut self, at: SimTime, command: Command) -> Result<Sequence, Error> {
        let answer = self.engine.submit(at, command.clone());
        self.note(
            Request::Submit { at, command },
            answer.map_or_else(Answer::Refused, Answer::Submitted),
        );
        answer
    }

    /// Prend un rendez-vous. Voir [`Engine::schedule`].
    ///
    /// # Errors
    /// Comme [`Engine::schedule`]. Le refus est noté aussi.
    pub fn schedule(&mut self, at: SimTime) -> Result<AppointmentId, Error> {
        let answer = self.engine.schedule(at);
        self.note(
            Request::Schedule(at),
            answer.map_or_else(Answer::Refused, Answer::Scheduled),
        );
        answer
    }

    /// Annule un rendez-vous. Voir [`Engine::cancel`].
    pub fn cancel(&mut self, id: AppointmentId) -> bool {
        let cancelled = self.engine.cancel(id);
        self.note(Request::Cancel(id), Answer::Cancelled(cancelled));
        cancelled
    }

    fn note(&mut self, request: Request, answer: Answer) {
        self.journal.entries.push(Entry {
            received: self.engine.now(),
            request,
            answer,
        });
    }

    /// Met en pause. Voir [`Engine::pause`]. N'est pas noté.
    pub fn pause(&mut self) {
        self.engine.pause();
    }

    /// Quitte la pause. Voir [`Engine::resume`]. N'est pas noté.
    pub fn resume(&mut self) {
        self.engine.resume();
    }

    /// Change la vitesse. Voir [`Engine::set_speed`]. N'est pas noté.
    pub fn set_speed(&mut self, numerator: NonZeroU32, denominator: NonZeroU32) {
        self.engine.set_speed(numerator, denominator);
    }

    /// Avance d'un pas en pause. Voir [`Engine::step`].
    ///
    /// # Errors
    /// Comme [`Engine::step`].
    pub fn step(&mut self, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        self.engine.step(emit)?;
        self.journal.until = Some(self.engine.now());
        Ok(())
    }

    /// Avance selon le temps réel. Voir [`Engine::drive`].
    ///
    /// # Errors
    /// Comme [`Engine::drive`].
    pub fn drive(&mut self, elapsed: Duration, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        self.engine.drive(elapsed, emit)?;
        self.advanced();
        Ok(())
    }

    /// Avance jusqu'à une date. Voir [`Engine::run_until`].
    ///
    /// # Errors
    /// Comme [`Engine::run_until`].
    pub fn run_until(&mut self, target: SimTime, emit: impl FnMut(SimTime, Event)) -> Result<(), Error> {
        self.engine.run_until(target, emit)?;
        self.advanced();
        Ok(())
    }

    /// En pause, ces avances n'ont rien fait.
    fn advanced(&mut self) {
        if !self.engine.is_paused() {
            self.journal.until = Some(self.engine.now());
        }
    }
}

fn answer(engine: &mut Engine, request: &Request) -> Answer {
    match request {
        Request::Submit { at, command } => engine
            .submit(*at, command.clone())
            .map_or_else(Answer::Refused, Answer::Submitted),
        Request::Schedule(at) => engine
            .schedule(*at)
            .map_or_else(Answer::Refused, Answer::Scheduled),
        Request::Cancel(id) => Answer::Cancelled(engine.cancel(*id)),
    }
}

/// La cible ne précède jamais l'horloge : les dates d'un journal sont croissantes.
fn advance(engine: &mut Engine, target: SimTime, emit: &mut impl FnMut(SimTime, Event)) {
    let advanced = engine.run_until(target, emit);
    debug_assert!(advanced.is_ok(), "{advanced:?}");
}

fn visit_resources(entries: &mut [Entry], visit: &mut dyn FnMut(&mut ResourceId)) {
    for entry in entries {
        if let Request::Submit { command, .. } = &mut entry.request {
            command.visit_resources(visit);
        }
    }
}

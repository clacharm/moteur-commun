//! Programme `simwright` : lancer, sauvegarder et reprendre une simulation sans écran.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Arg, ArgAction, Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use serde::{Deserialize, Serialize};
use simwright::content::{self, Catalog, Diagnostic};
use simwright::engine::{self, Engine, Event, Facts, Observation, Side, SimTime, Subject};
use simwright::industry::{self, Status};
use simwright::localization::{Translations, requested_language};
use simwright::persistence::{self, load, save, write_file};
use simwright::resources;
use simwright::scenario::{self, Names, Scenario};
use simwright::units::Power;

const SECOND: u64 = 1_000_000_000;
const LOCALES: [&str; 2] = [
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

// Les textes de l'aide viennent de `locales/`, clés `help.<nom>`.
#[derive(Parser)]
#[command(name = "simwright", version)]
struct Arguments {
    #[command(subcommand)]
    action: Action,
    #[arg(long, value_name = "CODE", global = true)]
    lang: Option<String>,
}

#[derive(Subcommand)]
enum Action {
    Check {
        scenario: Option<PathBuf>,
        #[command(flatten)]
        content: Content,
    },
    Run {
        scenario: PathBuf,
        #[command(flatten)]
        content: Content,
        #[command(flatten)]
        advance: Advance,
    },
    Resume {
        saved: PathBuf,
        #[command(flatten)]
        content: Content,
        #[command(flatten)]
        advance: Advance,
    },
    Show {
        saved: PathBuf,
        #[command(flatten)]
        content: Content,
    },
}

#[derive(Args)]
struct Content {
    #[arg(long, value_name = "FILE", num_args = 1.., required = true)]
    content: Vec<PathBuf>,
}

#[derive(Args)]
struct Advance {
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(..=u64::MAX / SECOND))]
    until: u64,
    #[arg(long, value_name = "FILE")]
    save: Option<PathBuf>,
    #[arg(long)]
    events: bool,
}

/// Ce que ce programme ajoute à la sauvegarde du moteur.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Extra {
    simwright_cli: u32,
    names: Names,
}

/// Simulation en cours, avec les noms à afficher.
struct World {
    engine: Engine,
    names: Names,
    catalog: Catalog,
}

/// Textes dans la langue choisie.
struct Texts {
    translations: Translations,
    language: String,
}

impl Texts {
    fn say(&self, key: &str, arguments: &[(&str, &dyn Display)]) -> String {
        self.translations.text(&self.language, key, arguments)
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        std::fs::read_to_string(path)
            .map_err(|error| self.say("cli.error.read", &[("path", &path.display()), ("reason", &error)]))
    }

    fn catalog(&self, paths: &[PathBuf]) -> Result<Catalog, String> {
        let files = paths
            .iter()
            .map(|path| Ok((path.display().to_string(), self.read(path)?)))
            .collect::<Result<Vec<_>, String>>()?;
        Catalog::load(files.iter().map(|(name, text)| (name.as_str(), text.as_str())))
            .map_err(|problems| self.listed(&problems))
    }

    fn scenario(&self, path: &Path, catalog: &Catalog) -> Result<Scenario, String> {
        let text = self.read(path)?;
        Scenario::load(&path.display().to_string(), &text, catalog).map_err(|problems| self.listed(&problems))
    }

    fn resume(&self, path: &Path, catalog: Catalog) -> Result<World, String> {
        let loaded = load(&self.read(path)?, &catalog).map_err(|error| self.refusal(path, &error))?;
        let extra: Extra = toml::from_str(&loaded.application)
            .map_err(|_| self.say("cli.error.foreign", &[("path", &path.display())]))?;
        Ok(World {
            engine: loaded.engine,
            names: extra.names,
            catalog,
        })
    }

    /// Le texte traduit, suivi du détail utile pour corriger le fichier.
    fn refusal(&self, path: &Path, error: &persistence::Error) -> String {
        let mut reason = self.say(error.key(), &[]);
        match error {
            persistence::Error::UnknownResource(detail)
            | persistence::Error::ChangedResource(detail)
            | persistence::Error::Invalid(detail)
            | persistence::Error::Write(detail) => reason += &format!("\n{detail}"),
            persistence::Error::Version(_) | persistence::Error::UnnamedResource(_) => {}
        }
        self.say(
            "cli.error.save",
            &[("path", &path.display()), ("reason", &reason)],
        )
    }

    fn advance(&self, world: &mut World, advance: &Advance) -> Result<(), String> {
        let World {
            engine,
            names,
            catalog,
        } = world;
        engine
            .run_until(SimTime(advance.until * SECOND), |at, event| {
                if let Some(line) = self.event(names, catalog, at, event).filter(|_| advance.events) {
                    println!("{line}");
                }
            })
            .map_err(|error| self.say(error.key(), &[]))?;
        if let Some(path) = &advance.save {
            let text = toml::to_string(&Extra {
                simwright_cli: 1,
                names: world.names.clone(),
            })
            .map_err(|error| error.to_string())
            .and_then(|extra| {
                save(&world.engine, &world.catalog, &extra).map_err(|error| self.refusal(path, &error))
            })?;
            write_file(path, &text).map_err(|error| {
                self.say(
                    "cli.error.write",
                    &[("path", &path.display()), ("reason", &error)],
                )
            })?;
            // Une confirmation n'est pas un résultat : la sortie reste comparable.
            eprintln!("{}", self.say("cli.saved", &[("path", &path.display())]));
        }
        self.show(world);
        Ok(())
    }

    /// Ligne d'un événement. Ce programme ne crée ni système ni rendez-vous.
    fn event(&self, names: &Names, catalog: &Catalog, at: SimTime, event: Event) -> Option<String> {
        let date = seconds(at);
        let machine = |key, id, detail: &str| {
            let name = name(&names.machines, id);
            let arguments: [(&str, &dyn Display); 3] =
                [("date", &date), ("machine", &name), ("reason", &detail)];
            self.say(key, &arguments)
        };
        let battery = |key, id, power: u64| {
            let name = name(&names.batteries, id);
            let arguments: [(&str, &dyn Display); 3] =
                [("date", &date), ("battery", &name), ("power", &power)];
            self.say(key, &arguments)
        };
        let circuit = |key, id, power: u64| {
            let name = name(&names.circuits, id);
            let arguments: [(&str, &dyn Display); 3] =
                [("date", &date), ("circuit", &name), ("power", &power)];
            self.say(key, &arguments)
        };
        Some(match event {
            Event::Started(id) => machine("cli.event.started", id, ""),
            Event::Finished(id) => machine("cli.event.finished", id, ""),
            Event::MaintenanceStarted(id) => machine("cli.event.maintenance_started", id, ""),
            Event::MaintenanceFinished(id) => machine("cli.event.maintenance_finished", id, ""),
            Event::Blocked(id, cause) => machine("cli.event.blocked", id, &self.say(cause.key(), &[])),
            Event::MachineChanged(id, true) => machine("cli.event.enabled", id, ""),
            Event::MachineChanged(id, false) => machine("cli.event.disabled", id, ""),
            Event::PriorityChanged(id, priority) => machine("cli.event.priority", id, &priority.to_string()),
            Event::KeepInputsChanged(id, true) => machine("cli.event.keeps", id, ""),
            Event::KeepInputsChanged(id, false) => machine("cli.event.shares", id, ""),
            Event::CyclesChanged(id, Some(cycles)) => machine("cli.event.cycles", id, &cycles.to_string()),
            Event::CyclesChanged(id, None) => machine("cli.event.endless", id, ""),
            Event::Arrived {
                source,
                resource,
                delivered,
                lost,
            } => {
                let resource = catalog.resource(resource).map_or("?", |found| &found.key);
                let arguments: [(&str, &dyn Display); 5] = [
                    ("date", &date),
                    ("source", &name(&names.sources, source)),
                    ("resource", &resource),
                    ("delivered", &delivered),
                    ("lost", &lost),
                ];
                self.say("cli.event.arrived", &arguments)
            }
            Event::SourceChanged(id, enabled) => {
                let key = if enabled {
                    "cli.event.source_on"
                } else {
                    "cli.event.source_off"
                };
                let source = name(&names.sources, id);
                self.say(key, &[("date", &date), ("source", &source)])
            }
            Event::RecipeChanged(id) => machine("cli.event.recipe", id, ""),
            Event::RechargeChanged(id, power) => battery("cli.event.recharge", id, watts(power)),
            Event::RechargePriorityChanged(id, Some(priority)) => {
                battery("cli.event.recharge_priority", id, priority.into())
            }
            Event::RechargePriorityChanged(id, None) => battery("cli.event.recharge_own", id, 0),
            Event::PowerLimitChanged(Some(power)) => {
                let power = watts(power);
                self.say("cli.event.power_limit", &[("date", &date), ("power", &power)])
            }
            Event::PowerLimitChanged(None) => self.say("cli.event.power_unlimited", &[("date", &date)]),
            Event::Overheated(id) => circuit("cli.event.overheated", id, 0),
            Event::Cooled(id) => circuit("cli.event.cooled", id, 0),
            Event::HeatLoadChanged(id, power) => circuit("cli.event.heat_load", id, watts(power)),
            Event::CoolingChanged(id) => circuit("cli.event.cooling", id, 0),
            Event::Traded(_, quote) => {
                let reason = quote.shortfall.map(|cause| self.say(cause.key(), &[]));
                let key = if reason.is_some() {
                    "cli.event.partly_traded"
                } else {
                    "cli.event.traded"
                };
                let arguments: [(&str, &dyn Display); 4] = [
                    ("date", &date),
                    ("amount", &quote.amount),
                    ("total", &quote.total),
                    ("reason", &reason.unwrap_or_default()),
                ];
                self.say(key, &arguments)
            }
            Event::PricesChanged(id) => {
                let market = name(&names.markets, id);
                self.say("cli.event.prices", &[("date", &date), ("market", &market)])
            }
            Event::Observed { observation, .. } => {
                let arguments: [(&str, &dyn Display); 4] = [
                    ("date", &date),
                    ("observer", &name(&names.observers, observation.observer)),
                    ("sent", &seconds(observation.sent)),
                    ("facts", &self.facts(names, catalog, &observation)),
                ];
                self.say("cli.event.observed", &arguments)
            }
            Event::BatteryChanged(id, Some(battery)) => {
                machine("cli.event.battery", id, name(&names.batteries, battery))
            }
            Event::BatteryChanged(id, None) => machine("cli.event.common_power", id, ""),
            Event::BatteryCapacityChanged(id, capacity) => {
                let joules = capacity.joules().0;
                let battery = name(&names.batteries, id);
                let arguments: [(&str, &dyn Display); 3] =
                    [("date", &date), ("battery", &battery), ("capacity", &joules)];
                self.say("cli.event.battery_capacity", &arguments)
            }
            Event::CapacityChanged {
                place,
                resource,
                capacity,
            } => {
                let resource = catalog.resource(resource).map_or("?", |found| &found.key);
                let arguments: [(&str, &dyn Display); 4] = [
                    ("date", &date),
                    ("place", &name(&names.inventories, place)),
                    ("resource", &resource),
                    ("capacity", &capacity),
                ];
                self.say("cli.event.capacity", &arguments)
            }
            Event::SpaceChanged(place, capacity) => {
                let place = name(&names.inventories, place);
                let arguments: [(&str, &dyn Display); 3] =
                    [("date", &date), ("place", &place), ("capacity", &capacity)];
                self.say("cli.event.space", &arguments)
            }
            Event::LevelLow(id, low) => {
                let key = if low {
                    "cli.event.low"
                } else {
                    "cli.event.restored"
                };
                let alarm = name(&names.alarms, id);
                self.say(key, &[("date", &date), ("alarm", &alarm)])
            }
            Event::AlarmChanged(id) => {
                let alarm = name(&names.alarms, id);
                self.say("cli.event.alarm", &[("date", &date), ("alarm", &alarm)])
            }
            Event::Transferred(_) => self.say("cli.event.transferred", &[("date", &date)]),
            Event::Refused(_, refusal) => {
                let reason = self.say(refusal.key(), &[]);
                self.say("cli.event.refused", &[("date", &date), ("reason", &reason)])
            }
            Event::EnabledChanged(..) | Event::Tick(_) | Event::ScheduleExhausted(_) | Event::Due(_) => {
                return None;
            }
        })
    }

    fn status(&self, machine: &str, status: Status) -> String {
        let (mut date, mut reason) = (String::new(), String::new());
        let key = match status {
            Status::Ready => "cli.ready",
            Status::Done => "cli.done",
            Status::Stopped => "cli.stopped",
            Status::Running { until, .. } => {
                date = seconds(until);
                "cli.running"
            }
            Status::Maintenance { until, .. } => {
                date = seconds(until);
                "cli.maintenance"
            }
            Status::Blocked(cause) => {
                reason = self.say(cause.key(), &[]);
                "cli.blocked"
            }
        };
        let arguments: [(&str, &dyn Display); 3] =
            [("machine", &machine), ("date", &date), ("reason", &reason)];
        self.say(key, &arguments)
    }

    /// Ce que dit une observation, sans ses dates.
    fn facts(&self, names: &Names, catalog: &Catalog, observation: &Observation) -> String {
        match (observation.subject, observation.facts) {
            (Subject::Machine(id), Facts::Machine(status)) => self.status(name(&names.machines, id), status),
            (Subject::Market(id), Facts::Market(view)) => {
                let price = |price: Option<u64>| {
                    price.map_or_else(|| self.say("cli.no_price", &[]), |price| price.to_string())
                };
                let arguments: [(&str, &dyn Display); 4] = [
                    ("market", &name(&names.markets, id)),
                    ("stock", &view.stock),
                    ("buys", &price(view.buys)),
                    ("sells", &price(view.sells)),
                ];
                self.say("cli.seen_market", &arguments)
            }
            (Subject::Stock { place, resource }, Facts::Stock { total, .. }) => {
                let resource = catalog.resource(resource).map_or("?", |found| &found.key);
                let arguments: [(&str, &dyn Display); 3] = [
                    ("place", &name(&names.inventories, place)),
                    ("resource", &resource),
                    ("total", &total),
                ];
                self.say("cli.seen_stock", &arguments)
            }
            // Le moteur associe toujours un sujet et ses faits.
            _ => String::new(),
        }
    }

    fn show(&self, world: &World) {
        let engine = &world.engine;
        println!("{}", self.say("cli.date", &[("date", &seconds(engine.now()))]));
        println!(
            "{}",
            self.say("cli.energy", &[("joules", &engine.energy_used().joules().0)])
        );
        println!("\n{}", self.say("cli.stocks", &[]));
        for (place, id) in &world.names.inventories {
            if let Some(space) = engine.stores().space(*id) {
                let arguments: [(&str, &dyn Display); 3] = [
                    ("place", place),
                    ("used", &space.used),
                    ("capacity", &space.capacity),
                ];
                println!("  {}", self.say("cli.space", &arguments));
            }
            for resource in world.catalog.resources() {
                let balance = world
                    .catalog
                    .resource_id(&resource.key)
                    .and_then(|resource| engine.stores().balance(*id, resource));
                if let Some(balance) = balance {
                    let arguments: [(&str, &dyn Display); 5] = [
                        ("place", place),
                        ("resource", &resource.key),
                        ("total", &balance.total),
                        ("capacity", &balance.capacity),
                        ("reserved", &balance.reserved),
                    ];
                    // Sans limite propre, seule la place commune compte.
                    let key = if balance.capacity == u64::MAX {
                        "cli.stock.unlimited"
                    } else {
                        "cli.stock"
                    };
                    println!("  {}", self.say(key, &arguments));
                }
            }
        }
        if !world.names.batteries.is_empty() {
            println!("\n{}", self.say("cli.batteries", &[]));
        }
        for (battery, id) in &world.names.batteries {
            let Some(state) = engine.battery(*id) else {
                continue;
            };
            let arguments: [(&str, &dyn Display); 5] = [
                ("battery", battery),
                ("charge", &state.charge.joules().0),
                ("capacity", &state.capacity.joules().0),
                ("power", &watts(state.recharge)),
                ("received", &watts(state.received)),
            ];
            let key = if state.priority.is_some() {
                "cli.battery.shared"
            } else {
                "cli.battery"
            };
            println!("  {}", self.say(key, &arguments));
        }
        if !world.names.circuits.is_empty() {
            println!("\n{}", self.say("cli.circuits", &[]));
        }
        for (circuit, id) in &world.names.circuits {
            let Some(state) = engine.circuit(*id) else {
                continue;
            };
            let input = watts(state.load).saturating_add(watts(state.produced));
            let arguments: [(&str, &dyn Display); 4] = [
                ("circuit", circuit),
                ("heat", &state.heat.joules().0),
                ("input", &input),
                ("evacuated", &watts(state.evacuated)),
            ];
            println!("  {}", self.say("cli.circuit", &arguments));
        }
        if !world.names.markets.is_empty() {
            println!("\n{}", self.say("cli.markets", &[]));
        }
        for (key, id) in &world.names.markets {
            let Some(market) = engine.market(*id) else {
                continue;
            };
            let stock = engine
                .stores()
                .balance(market.place, market.resource)
                .map_or(0, |balance| balance.total);
            let price = |side| {
                market
                    .price(side, stock)
                    .map_or_else(|| self.say("cli.no_price", &[]), |price| price.to_string())
            };
            let arguments: [(&str, &dyn Display); 4] = [
                ("market", key),
                ("buys", &price(Side::Sell)),
                ("sells", &price(Side::Buy)),
                ("lot", &market.lot),
            ];
            println!("  {}", self.say("cli.market", &arguments));
        }
        if !world.names.observers.is_empty() {
            println!("\n{}", self.say("cli.observers", &[]));
        }
        for (observer, id) in &world.names.observers {
            for observation in engine.observations(*id) {
                let arguments: [(&str, &dyn Display); 3] = [
                    ("observer", observer),
                    ("sent", &seconds(observation.sent)),
                    ("facts", &self.facts(&world.names, &world.catalog, observation)),
                ];
                println!("  {}", self.say("cli.known", &arguments));
            }
        }
        if !world.names.alarms.is_empty() {
            println!("\n{}", self.say("cli.alarms", &[]));
        }
        for (alarm, id) in &world.names.alarms {
            let key = match engine.alarm(*id) {
                None => continue,
                Some(state) if state.low => "cli.alarm.low",
                Some(_) => "cli.alarm",
            };
            println!("  {}", self.say(key, &[("alarm", alarm)]));
        }
        println!("\n{}", self.say("cli.machines", &[]));
        for (machine, id) in &world.names.machines {
            let Some(status) = engine.machine(*id) else {
                continue;
            };
            println!("  {}", self.status(machine, status));
            if let Some(wear) = engine.wear(*id) {
                let arguments: [(&str, &dyn Display); 3] = [
                    ("machine", machine),
                    ("cycles", &wear.cycles),
                    ("limit", &wear.limit),
                ];
                println!("  {}", self.say("cli.wear", &arguments));
            }
        }
    }

    fn listed(&self, problems: &[Diagnostic]) -> String {
        let lines: Vec<_> = problems
            .iter()
            .map(|problem| problem.translate(|key, arguments| self.say(key, arguments)))
            .collect();
        lines.join("\n")
    }

    fn answer(&self, action: &Action) -> Result<(), String> {
        match action {
            Action::Check { scenario, content } => {
                let catalog = self.catalog(&content.content)?;
                if let Some(path) = scenario {
                    self.scenario(path, &catalog)?;
                }
                let (resources, recipes) = (catalog.resources().count(), catalog.recipes().count());
                println!(
                    "{}",
                    self.say("cli.valid", &[("resources", &resources), ("recipes", &recipes)])
                );
                Ok(())
            }
            Action::Run {
                scenario,
                content,
                advance,
            } => {
                let catalog = self.catalog(&content.content)?;
                let Scenario { engine, names, .. } = self.scenario(scenario, &catalog)?;
                let mut world = World {
                    engine,
                    names,
                    catalog,
                };
                self.advance(&mut world, advance)
            }
            Action::Resume {
                saved,
                content,
                advance,
            } => {
                let mut world = self.resume(saved, self.catalog(&content.content)?)?;
                self.advance(&mut world, advance)
            }
            Action::Show { saved, content } => {
                self.show(&self.resume(saved, self.catalog(&content.content)?)?);
                Ok(())
            }
        }
    }
}

/// Puissance en watts entiers : les fichiers n'en contiennent pas d'autres.
fn watts(power: Power) -> u64 {
    power.milliwatts() / 1_000
}

fn name<T: PartialEq>(names: &BTreeMap<String, T>, wanted: T) -> &str {
    names
        .iter()
        .find(|(_, id)| **id == wanted)
        .map_or("?", |(name, _)| name)
}

/// Secondes exactes, avec une partie décimale seulement si elle est utile.
fn seconds(date: SimTime) -> String {
    let (whole, rest) = (date.0 / SECOND, date.0 % SECOND);
    if rest == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{rest:09}").trim_end_matches('0').to_owned()
    }
}

/// Remplace les textes de l'aide par ceux de la langue choisie.
fn localized(command: clap::Command, texts: &Texts) -> clap::Command {
    let say = |key: &str| texts.say(&format!("help.{key}"), &[]);
    let mut template = format!("{{about}}\n\n{} {{usage}}\n", say("usage"));
    for (present, key, part) in [
        (command.has_subcommands(), "commands", "subcommands"),
        (
            command.get_positionals().next().is_some(),
            "arguments",
            "positionals",
        ),
        (true, "options", "options"),
    ] {
        if present {
            template += &format!("\n{}\n{{{part}}}\n", say(key));
        }
    }
    let about = match command.get_name() {
        "simwright" => say("about"),
        name => say(name),
    };
    command
        .about(about)
        .help_template(template)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .arg(Arg::new("help").short('h').long("help").action(ArgAction::Help))
        .mut_args(|argument| {
            let text = say(argument.get_id().as_str());
            argument.help(text)
        })
        .mut_subcommands(|command| localized(command, texts))
}

fn main() -> ExitCode {
    let files = LOCALES
        .iter()
        .chain(engine::LOCALES)
        .chain(resources::LOCALES)
        .chain(industry::LOCALES)
        .chain(persistence::LOCALES)
        .chain(content::LOCALES)
        .chain(scenario::LOCALES);
    let translations = match Translations::new("en", files.copied()) {
        Ok(translations) => translations,
        Err(error) => {
            eprintln!("locales: {error}");
            return ExitCode::FAILURE;
        }
    };
    let request = requested_language(std::env::args(), |name| std::env::var(name).ok());
    let language = translations.choose(&request).to_owned();
    let texts = Texts {
        translations,
        language,
    };
    let version = Arg::new("version")
        .short('V')
        .long("version")
        .action(ArgAction::Version);
    let command = localized(Arguments::command().arg(version), &texts);
    let arguments = Arguments::from_arg_matches(&command.get_matches()).unwrap_or_else(|error| error.exit());
    match texts.answer(&arguments.action) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

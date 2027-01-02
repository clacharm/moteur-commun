# Simwright

[![CI](https://github.com/clacharm/simwright/actions/workflows/ci.yml/badge.svg)](https://github.com/clacharm/simwright/actions/workflows/ci.yml)

A deterministic, modular simulation engine in stable Rust that runs without any graphical interface. It is independent of the programs that use it: a game, a teaching tool or a command-line simulation brings its own content and rules. Its first name, until January 2027, was *Moteur commun*.

**Status: early prototype, phase 5 of 6.** The engine runs machines that turn stocks into products, with power and energy limits or on batteries, wear out and get repaired. Resources, recipes and scenarios come from files. A simulation can be saved and resumed exactly. A command-line program runs, saves and resumes scenarios. The API will change.

## What works today

The `simwright` library gives access to everything. Behind it, the workspace holds nine libraries:

- [`sim_core`](crates/sim_core/src/lib.rs): simulated dates, strictly positive durations and the ordered agenda.
- [`sim_engine`](crates/sim_engine/src/lib.rs): drives time and exposes commands, queries and events.
- [`sim_units`](crates/sim_units/src/lib.rs): exact mass, power and energy. Mixing two of them does not compile.
- [`sim_resources`](crates/sim_resources/src/lib.rs): stocks, reservations and transfers. Each operation succeeds completely or changes nothing.
- [`sim_industry`](crates/sim_industry/src/lib.rs): recipes, machines and the reasons why they stop.
- [`sim_content`](crates/sim_content/src/lib.rs): reads resources and recipes from TOML files and reports every error with its file and line.
- [`sim_scenario`](crates/sim_scenario/src/lib.rs): reads the start of a simulation from a TOML file: stocks, machines and dated commands. See the [reference workshop](examples/workshop/scenario.toml).
- [`sim_persistence`](crates/sim_persistence/src/lib.rs): saves a simulation to a TOML text and resumes it exactly. Damaged files are refused.
- [`sim_replay`](crates/sim_replay/src/lib.rs): records the requests of a game and replays it to get the same state and events.
- [`sim_localization`](crates/sim_localization/src/lib.rs): translated texts, one TOML file per language.

The only direct external dependencies of the library are `toml` and `serde`. The command-line program, in [`sim_cli`](crates/sim_cli/src/main.rs), also uses `clap`.

You can register periodic systems, enable or suspend them with dated commands, pause, step, resume, and run at any rational speed.

## Use it in your project

Read **[Using Simwright](docs/USING.md)**: one short guide with tested examples, written for people and for coding agents. You do not need to read the source code. The exact signatures are in the [API index](docs/API.md).

## Try it

You need Rust 1.89 or later.

```bash
git clone https://github.com/clacharm/simwright.git
cd simwright
cargo test --workspace --locked
cargo doc --workspace --no-deps --open
```

Run the [reference workshop](examples/workshop/scenario.toml), save it at 155 s, then resume it:

```bash
cargo run -p sim_cli -- run examples/workshop/scenario.toml --content examples/workshop/content.toml --until 155 --save /tmp/workshop.toml
cargo run -p sim_cli -- resume /tmp/workshop.toml --content examples/workshop/content.toml --until 500 --events
```

`check` only verifies files, and `show` prints the state of a save. Texts are in English or French: add `--lang en` or `--lang fr`.

A system called every 10 simulated seconds, run for 300 seconds:

```rust
use sim_engine::{Engine, SimDuration, SimTime, SystemId};

let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
engine.register(SystemId(7), SimDuration::from_secs(10).unwrap()).unwrap();
let mut count = 0;
engine.run_until(SimTime(300_000_000_000), |_, _| count += 1).unwrap();
assert_eq!(count, 30);
```

The [integration tests](crates/sim_engine/tests/timeline.rs) show the other features.

## How time works

- Date 0 is the initial state. A system registered at date 0 with a 10 s period is called at 10 s, 20 s, 30 s and so on.
- At equal dates, commands run before periodic systems. Suspending a system at 20 s cancels its call at 20 s; enabling it again at 25 s makes the next call happen at 30 s.
- A command must target a date strictly after the current one.
- `run_until` goes straight to an absolute date, included. While paused, only `step` moves time, by one reference step.
- `drive` takes the real time elapsed since the host's last call, without any paused time. Fractions of a nanosecond are carried over: at speed 1/3, three 1 ns intervals advance the simulation by exactly 1 ns. Changing the speed ratio resets that remainder.

## How stocks work

A job reserves its inputs and the room for its outputs, then it is completed or released:

```rust
use sim_resources::{Line, ResourceId, Stores};

let (wood, chair) = (ResourceId(1), ResourceId(2));
let mut stores = Stores::default();
let shelf = stores.add_inventory().unwrap();
stores.open(shelf, wood, 100, 10).unwrap(); // capacity 100, 10 in stock
stores.open(shelf, chair, 5, 0).unwrap();

let job = stores.reserve(&[Line::new(shelf, wood, 4)], &[Line::new(shelf, chair, 1)]).unwrap();
assert_eq!(stores.balance(shelf, wood).unwrap().free(), 6);
stores.complete(job).unwrap();
assert_eq!(stores.balance(shelf, chair).unwrap().total, 1);
```

Amounts are whole numbers: pieces, or multiples of a fixed mass chosen for each resource. A mass that would need rounding is refused.

## Translations

Each language is one TOML file: keys on the left, text on the right, values in braces.

```toml
schema_version = 1
locale = "de"

[messages]
"engine.error.unknown_system" = "unbekanntes System"
```

The engine ships its own texts in English and French. An application adds its files to them. A request such as `de_AT.UTF-8` uses `de-AT`, then `de`, then the reference language. `problems()` lists missing texts, unknown keys and wrong placeholders, so a test can refuse an incomplete translation. Plural rules and number formats are not handled yet. To add a language, see [how to translate](CONTRIBUTING.md#translate).

## Design choices

- **Ordered agenda.** A `BTreeMap` keeps events sorted, which gives saved games a stable order, and the payload needs neither `Ord` nor `Clone`. Insertion and removal cost O(log n).
- **Events through a callback.** The engine passes each event to an `FnMut` and stores no history. Static dispatch avoids one allocation per event, and the exclusive borrow prevents the callback from changing the agenda being processed.
- **Measured limits.** An event costs about 0.3 µs, even with 100,000 machines that finish at different dates. Many blocked machines still cost more, because each end of cycle examines all of them. See the [measurements](docs/mesures.md), in French.
- **Known cost.** A suspended system keeps its appointments, so it still costs one visit per period.

## Roadmap

| Phase | Content | Status |
|---|---|---|
| 1 | Clock, agenda, driver | Done |
| 2 | Units, resources, first content catalogue | Done |
| 3 | Recipes and machines | Done |
| 4 | Saved games | Done |
| 5 | Scenarios, command-line program, measurements | Done |
| 6 | Logistics, economy, agents, energy and heat, as applications need them | Next |

## Design documents

They are in French:

- [Specifications and roadmap](docs/specifications.md)
- [Rules for applications](docs/architecture-clients.md)
- [Content and editors](docs/contenus-editeurs.md)
- [Example content in TOML](examples/content/README.md) (a model for later; only resources and recipes are loaded from it today)
- [Measurements](docs/mesures.md)
- [Quality requirements](docs/exigences.md)

See also the [changelog](CHANGELOG.md) and [how to contribute](CONTRIBUTING.md).

## Projects using this engine

- [Deep Belt](https://github.com/clacharm/deep-belt): prospecting, mining and trading in space.
- [Objectif Noël](https://github.com/clacharm/objectif-noel): industrial management at the North Pole.

Both are early prototypes that have only started to adopt the engine.

## License

Copyright (C) 2027 Cédric Lacharmoise. Released under [GPL-3.0-or-later](LICENSE).

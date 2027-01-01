# Moteur commun

[![CI](https://github.com/clacharm/moteur-commun/actions/workflows/ci.yml/badge.svg)](https://github.com/clacharm/moteur-commun/actions/workflows/ci.yml)

A deterministic, modular simulation engine in stable Rust that runs without any graphical interface. *Moteur commun* is French for "shared engine": it is built for two games, [Deep Belt](https://github.com/clacharm/deep-belt) and [Objectif Noël](https://github.com/clacharm/objectif-noel).

**Status: early prototype, phase 1 of 6.** The engine has a clock, an agenda and periodic systems. Resources, industry, saved games and the command-line program are specified but not written yet. The API will change.

## What works today

The workspace holds two libraries with no external dependency:

- [`sim_core`](crates/sim_core/src/lib.rs): simulated dates, strictly positive durations and the ordered agenda.
- [`sim_engine`](crates/sim_engine/src/lib.rs): drives time and exposes commands, queries and events.

You can register periodic systems, enable or suspend them with dated commands, pause, step, resume, and run at any rational speed.

## Try it

You need Rust 1.89 or later.

```bash
git clone https://github.com/clacharm/moteur-commun.git
cd moteur-commun
cargo test --workspace --locked
cargo doc --workspace --no-deps --open
```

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

## Design choices

- **Ordered agenda.** A `BTreeMap` keeps events sorted, which will help saved games, and the payload needs neither `Ord` nor `Clone`. Insertion and removal cost O(log n).
- **Events through a callback.** The engine passes each event to an `FnMut` and stores no history. Static dispatch avoids one allocation per event, and the exclusive borrow prevents the callback from changing the agenda being processed.
- **Known cost.** A suspended system keeps its appointments, so it still costs one visit per period.

## Roadmap

| Phase | Content | Status |
|---|---|---|
| 1 | Clock, agenda, driver | Done |
| 2 | Units, resources, first content catalogue | Next |
| 3 | Recipes and machines | Planned |
| 4 | Saved games | Planned |
| 5 | Scenarios, command-line program, measurements | Planned |
| 6 | Logistics, economy, agents, energy and heat, as the games need them | Planned |

## Documentation

The design documents are in French:

- [Specifications and roadmap](docs/specifications.md)
- [Contracts with the two games](docs/architecture-jeux.md)
- [Content and editors](docs/contenus-editeurs.md)
- [Example content in TOML](examples/content/README.md) (an illustration: the engine does not load it yet)
- [Quality requirements](docs/exigences.md)

See also the [changelog](CHANGELOG.md) and [how to contribute](CONTRIBUTING.md).

## License

Copyright (C) 2027 Cédric Lacharmoise. Released under [GPL-3.0-or-later](LICENSE).

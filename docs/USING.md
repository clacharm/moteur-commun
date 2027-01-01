# Using Moteur commun

This guide is for people and coding agents who **use** the engine. It is meant to be enough: you should not need to read the source code. Every Rust example below is compiled and run by the tests.

- Exact signatures of everything public: `docs/API.md`, generated from the code.
- Details of one function: its documentation comment, shown by your editor or by `cargo doc --open` (in French).

## Install

Add one dependency, pinned to a commit:

```toml
[dependencies]
moteur_commun = { git = "https://github.com/clacharm/moteur-commun", rev = "<full commit id>" }
```

Read this guide at that same commit: the API still changes. If you use `cargo-deny`, add the repository to `allow-git`.

## Find what you need

| You want to | Use |
|---|---|
| Advance time, pause, step, change speed | `engine::Engine` |
| Run something at a regular interval | `Engine::register`, then react to `Event::Tick` |
| Store things, reserve them, move them | `resources::Stores` |
| Describe resources in files | `content::Catalog` |
| Compute with mass, power or energy | `units::{Mass, Power, Energy}` |
| Show texts in several languages | `localization::Translations` |

**Not available yet:** recipes, machines, one-off appointments, saved games, scenarios, transport, money, agents, heat. Do not look for them in the code, and do not assume they exist. The roadmap is in the README.

## Rules to know

1. **The application owns the world.** The engine keeps the time and tells you what happened. You keep `Engine`, `Stores` and your own state side by side.
2. **Nothing is half done.** An operation that returns an error has changed nothing.
3. **No rounding.** Amounts are whole numbers. A conversion that would lose something returns `None`.
4. **Same inputs, same results.** Do not read the system clock, and do not loop over a `HashMap`, in code that changes the world.
5. **Errors are values.** Match on them. To show one to a user, translate its `key()`.

## Advance time

`SimTime` is a date and `SimDuration` a length, both in nanoseconds. Date 0 is the start. The first tick comes after one full period, and the target date is included.

```rust
use moteur_commun::engine::{Command, Engine, Event, SimDuration, SimTime, SystemId};

const SECOND: u64 = 1_000_000_000;
const PUMP: SystemId = SystemId(1);

let mut engine = Engine::new(SimDuration::from_secs(1).unwrap()); // length of one manual step
engine.register(PUMP, SimDuration::from_secs(10).unwrap()).unwrap();

// A command needs a date later than now. At equal dates it runs before the ticks.
engine.submit(SimTime(20 * SECOND), Command::SetEnabled(PUMP, false)).unwrap();

let mut ticks = Vec::new();
engine.run_until(SimTime(30 * SECOND), |date, event| {
    if event == Event::Tick(PUMP) {
        ticks.push(date.0 / SECOND);
    }
}).unwrap();
assert_eq!(ticks, [10]);

// While paused, only `step` moves time.
engine.pause();
engine.step(|_, _| {}).unwrap();
assert_eq!(engine.now(), SimTime(31 * SECOND));
engine.resume();
```

In a real-time program, call `drive` with the time elapsed since your last call, instead of `run_until`. The speed is a fraction of two non-zero numbers:

```rust
use moteur_commun::engine::{Engine, SimDuration, SimTime};
use std::{num::NonZeroU32, time::Duration};

let mut engine = Engine::new(SimDuration::from_secs(1).unwrap());
engine.set_speed(NonZeroU32::new(3).unwrap(), NonZeroU32::new(1).unwrap()); // three times faster
engine.drive(Duration::from_secs(2), |_, _| {}).unwrap();
assert_eq!(engine.now(), SimTime(6_000_000_000));
```

To read the state, use `now`, `is_paused` and `enabled`.

The closure cannot use the engine, which is already busy. Collect what you need, then act after the call.

## Store, reserve, transfer

An inventory accepts a resource once you `open` it with a capacity. For a job, reserve the inputs and the room for the outputs together, then `complete` or `release` it, once.

```rust
use moteur_commun::resources::{Line, Refusal, ResourceId, Stores};

let (wood, chair) = (ResourceId(1), ResourceId(2));
let mut stores = Stores::default();
let (shelf, shop) = (stores.add_inventory().unwrap(), stores.add_inventory().unwrap());
stores.open(shelf, wood, 100, 5).unwrap(); // capacity 100, 5 in stock
stores.open(shelf, chair, 10, 0).unwrap();
stores.open(shop, chair, 10, 0).unwrap();

let inputs = [Line::new(shelf, wood, 4)];
let outputs = [Line::new(shelf, chair, 1)];
let job = stores.reserve(&inputs, &outputs).unwrap();

// Reserved wood is still there, but no longer free.
let balance = stores.balance(shelf, wood).unwrap();
assert_eq!((balance.total, balance.free()), (5, 1));
assert!(matches!(
    stores.reserve(&inputs, &outputs),
    Err(Refusal::NotEnoughStock { free: 1, .. })
));

stores.complete(job).unwrap();
stores.transfer(Line::new(shelf, chair, 1), shop).unwrap();
assert_eq!(stores.balance(shop, chair).unwrap().total, 1);
```

To read the state, use `balance` (with `free` and `room`) and `pending`, the number of open jobs.

Room freed by the inputs does not count for the outputs: the inputs are still there during the job.

## Describe resources in files

You read the files yourself and give their name and text. Keys look like `space:name`, in lowercase ASCII. Without `quantum_mg`, a resource counts objects; with it, one unit of stock is that mass.

```rust
use moteur_commun::{content::Catalog, units::Mass};

let text = r#"
schema_version = 1

[[resources]]
id = "mine:ore"
unit = "kilogram"
quantum_mg = 1_000_000
"#;
let catalog = Catalog::load([("ore.toml", text)]).unwrap();
let id = catalog.resource_id("mine:ore").unwrap(); // give this to `Stores`
let ore = catalog.resource(id).unwrap();
assert_eq!(ore.amount_of(Mass::from_kilograms(6_000).unwrap()), Some(6_000));
assert_eq!(ore.amount_of(Mass::from_grams(1).unwrap()), None); // would need rounding

// All the errors come at once, with their place.
let errors = Catalog::load([("bad.toml", "schema_version = 1\ncolour = 2")]).unwrap_err();
assert_eq!(errors[0].to_string(), "bad.toml:2: colour: unknown field");
```

`resources` lists every definition in the order of the keys. A `ResourceId` may change when the content changes. Save the keys, never the identifiers.

## Put them together

Each tick finishes a job and starts the next one. The world stops by itself when the wood runs out.

```rust
use moteur_commun::engine::{Engine, SimDuration, SimTime, SystemId};
use moteur_commun::resources::{Line, ResourceId, Stores};
use moteur_commun::units::{Energy, Power};

let (wood, chair) = (ResourceId(1), ResourceId(2));
let mut stores = Stores::default();
let shelf = stores.add_inventory().unwrap();
stores.open(shelf, wood, 100, 10).unwrap();
stores.open(shelf, chair, 100, 0).unwrap();

let cycle = SimDuration::from_secs(10).unwrap();
let mut engine = Engine::new(cycle);
engine.register(SystemId(1), cycle).unwrap();

let start = |stores: &mut Stores| {
    stores.reserve(&[Line::new(shelf, wood, 4)], &[Line::new(shelf, chair, 1)]).ok()
};
let mut job = start(&mut stores);
let mut energy = Energy::default();
engine.run_until(SimTime(60_000_000_000), |_, _| {
    if let Some(done) = job.take() {
        stores.complete(done).unwrap();
        energy = energy.checked_add(Power::from_watts(500).unwrap().during(cycle)).unwrap();
        job = start(&mut stores);
    }
}).unwrap();

assert_eq!(stores.balance(shelf, chair).unwrap().total, 2);
assert_eq!(stores.balance(shelf, wood).unwrap().total, 2);
assert_eq!(energy, Energy::from_joules(10_000));
```

## Show texts in several languages

Write one TOML file per language and include it in your program. Add the files of the engine, so that its errors are translated too.

```rust
use moteur_commun::localization::{Translations, requested_language};
use moteur_commun::{engine, resources};

let en = "schema_version = 1\nlocale = \"en\"\n[messages]\n\"stock.left\" = \"Left: {count}\"";
let fr = "schema_version = 1\nlocale = \"fr\"\n[messages]\n\"stock.left\" = \"Reste : {count}\"";
let files = [en, fr].into_iter()
    .chain(engine::LOCALES.iter().copied())
    .chain(resources::LOCALES.iter().copied());
let texts = Translations::new("en", files).unwrap();
assert!(texts.problems().is_empty()); // put this line in one of your tests

// `--lang`, then the system language, then the reference language.
let request = requested_language(std::env::args(), |name| std::env::var(name).ok());
let _language = texts.choose(&request);

assert_eq!(texts.text("fr", "stock.left", &[("count", &3)]), "Reste : 3");
assert_eq!(texts.text("fr", engine::Error::UnknownSystem.key(), &[]), "système inconnu");
```

## When something is missing

Do not copy or patch the engine in your project. If the need is generic, open an issue on the engine with the use case, the inputs, the results and the possible errors. If it only makes sense in your world, write it in your application.

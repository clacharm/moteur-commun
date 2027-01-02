# Public API

Generated from the code. Do not edit: run `UPDATE_API=1 cargo test -p simwright --test documentation`.

For explanations and examples, read [USING.md](USING.md).

## `simwright::engine`

```rust
pub struct SystemId(pub u64);

pub struct AppointmentId(/* private */);

// impl AppointmentId
pub fn number(self) -> u64

pub enum Command {
    SetEnabled(SystemId, bool),
    SetMachine(MachineId, bool),
    SetPriority(MachineId, u32),
    SetKeepInputs(MachineId, bool),
    SetCycles {
        machine: MachineId,
        cycles: Option<u64>,
    },
    SetBattery {
        machine: MachineId,
        battery: Option<BatteryId>,
    },
    SetBatteryCapacity(BatteryId, Energy),
    SetCapacity {
        place: InventoryId,
        resource: ResourceId,
        capacity: u64,
    },
    LimitSpace {
        place: InventoryId,
        capacity: u64,
    },
    SetAlarm(AlarmId, Alarm),
    SetRecharge(BatteryId, Power),
    SetRechargePriority {
        battery: BatteryId,
        priority: Option<u32>,
    },
    SetPowerLimit {
        limit: Option<Power>,
    },
    SetHeatLoad(CircuitId, Power),
    SetCooling {
        circuit: CircuitId,
        cooling: Vec<CoolingStep>,
    },
    SetRecipe {
        machine: MachineId,
        recipe: Recipe,
        from: InventoryId,
        to: InventoryId,
    },
    Maintain(MachineId),
    SetSource(SourceId, bool),
    Trade(Trade),
    SetPrices {
        market: MarketId,
        prices: Prices,
    },
    Observe {
        observer: ObserverId,
        subject: Subject,
        delay: Option<SimDuration>,
    },
    Transfer(Line, InventoryId),
    TransferAll(Vec<(Line, InventoryId)>),
}

// impl Command
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))

pub enum Event {
    EnabledChanged(SystemId, bool),
    Tick(SystemId),
    ScheduleExhausted(SystemId),
    Due(AppointmentId),
    Started(MachineId),
    Finished(MachineId),
    MaintenanceStarted(MachineId),
    MaintenanceFinished(MachineId),
    Blocked(MachineId, Blocked),
    MachineChanged(MachineId, bool),
    PriorityChanged(MachineId, u32),
    KeepInputsChanged(MachineId, bool),
    CyclesChanged(MachineId, Option<u64>),
    RecipeChanged(MachineId),
    BatteryChanged(MachineId, Option<BatteryId>),
    BatteryCapacityChanged(BatteryId, Energy),
    CapacityChanged {
        place: InventoryId,
        resource: ResourceId,
        capacity: u64,
    },
    SpaceChanged(InventoryId, u64),
    LevelLow(AlarmId, bool),
    AlarmChanged(AlarmId),
    RechargeChanged(BatteryId, Power),
    RechargePriorityChanged(BatteryId, Option<u32>),
    PowerLimitChanged(Option<Power>),
    Overheated(CircuitId),
    Cooled(CircuitId),
    HeatLoadChanged(CircuitId, Power),
    CoolingChanged(CircuitId),
    Arrived {
        source: SourceId,
        resource: ResourceId,
        delivered: u64,
        lost: u64,
    },
    SourceChanged(SourceId, bool),
    Traded(Sequence, Quote),
    PricesChanged(MarketId),
    Observed {
        observation: Observation,
        latest: bool,
    },
    Transferred(Sequence),
    Refused(Sequence, Refusal),
}

pub const LOCALES: &[&str]

pub enum Error {
    ClosedTime,
    PastTarget,
    DuplicateSystem,
    UnknownSystem,
    UnknownMachine,
    UnknownBattery,
    UnknownCircuit,
    InvalidCooling,
    NoMaintenance,
    MaintenanceRunning,
    UnknownSource,
    InvalidSource,
    UnknownMarket,
    InvalidMarket,
    UnknownObserver,
    InvalidTrade,
    UnknownStock,
    UnknownAlarm,
    TimeOverflow,
    SequenceExhausted,
    Running,
}

// impl Error
pub fn key(self) -> &'static str

pub struct Engine {
    // private fields
}

// impl Engine
pub fn new(step_size: SimDuration) -> Self
pub fn now(&self) -> SimTime
pub fn same_world(&self, other: &Self) -> bool
pub fn is_paused(&self) -> bool
pub fn pause(&mut self)
pub fn resume(&mut self)
pub fn set_speed(&mut self, numerator: NonZeroU32, denominator: NonZeroU32)
pub fn register(&mut self, id: SystemId, period: SimDuration) -> Result<(), Error>
pub fn enabled(&self, id: SystemId) -> Option<bool>
pub fn submit(&mut self, at: SimTime, command: Command) -> Result<Sequence, Error>
pub fn schedule(&mut self, at: SimTime) -> Result<AppointmentId, Error>
pub fn cancel(&mut self, id: AppointmentId) -> bool
pub fn add_source(&mut self, source: Source) -> Result<SourceId, Error>
pub fn set_source(&mut self, id: SourceId, enabled: bool) -> Result<(), Error>
pub fn source(&self, id: SourceId) -> Option<SourceState>
pub fn add_market(&mut self, market: Market) -> Result<MarketId, Error>
pub fn market(&self, id: MarketId) -> Option<&Market>
pub fn quote(&self, trade: &Trade) -> Result<Quote, Error>
pub fn set_prices(&mut self, id: MarketId, prices: Prices) -> Result<(), Error>
pub fn add_observer(&mut self) -> ObserverId
pub fn observe(
    &mut self,
    observer: ObserverId,
    subject: Subject,
    delay: Option<SimDuration>,
) -> Result<(), Error>
pub fn known(&self, observer: ObserverId, subject: Subject) -> Option<&Observation>
pub fn observations(&self, observer: ObserverId) -> impl Iterator<Item = &Observation>
pub fn estimate(&self, observer: ObserverId, trade: &Trade) -> Result<Option<Quote>, Error>
pub fn add_alarm(&mut self, alarm: Alarm) -> Result<AlarmId, Error>
pub fn set_alarm(&mut self, id: AlarmId, alarm: Alarm) -> Result<(), Error>
pub fn alarm(&self, id: AlarmId) -> Option<AlarmState>
pub fn stock_gauge(&self, place: InventoryId, resource: ResourceId) -> Option<StockGauge>
pub fn stores(&self) -> &Stores
pub fn stores_mut(&mut self) -> &mut Stores
pub fn add_machine(&mut self, recipe: Recipe, from: InventoryId, to: InventoryId) -> MachineId
pub fn set_cycles(&mut self, id: MachineId, cycles: Option<u64>) -> Result<(), Error>
pub fn set_priority(&mut self, id: MachineId, priority: u32) -> Result<(), Error>
pub fn set_keep_inputs(&mut self, id: MachineId, keep: bool) -> Result<(), Error>
pub fn set_recipe(
    &mut self,
    id: MachineId,
    recipe: Recipe,
    from: InventoryId,
    to: InventoryId,
) -> Result<(), Error>
pub fn set_maintenance(&mut self, id: MachineId, maintenance: Option<Maintenance>) -> Result<(), Error>
pub fn wear(&self, id: MachineId) -> Option<Wear>
pub fn add_battery(&mut self, battery: Battery) -> BatteryId
pub fn set_battery(&mut self, id: MachineId, battery: Option<BatteryId>) -> Result<(), Error>
pub fn set_battery_capacity(&mut self, id: BatteryId, capacity: Energy) -> Result<(), Error>
pub fn set_recharge(&mut self, id: BatteryId, power: Power) -> Result<(), Error>
pub fn set_recharge_priority(&mut self, id: BatteryId, priority: Option<u32>) -> Result<(), Error>
pub fn battery(&self, id: BatteryId) -> Option<BatteryState>
pub fn add_circuit(&mut self, circuit: Circuit) -> Result<CircuitId, Error>
pub fn set_circuit(&mut self, id: MachineId, link: Option<HeatLink>) -> Result<(), Error>
pub fn set_heat_load(&mut self, id: CircuitId, power: Power) -> Result<(), Error>
pub fn set_cooling(&mut self, id: CircuitId, cooling: Vec<CoolingStep>) -> Result<(), Error>
pub fn circuit(&self, id: CircuitId) -> Option<CircuitState>
pub fn machine(&self, id: MachineId) -> Option<Status>
pub fn set_power_limit(&mut self, limit: Option<Power>)
pub fn set_energy_budget(&mut self, budget: Option<Energy>)
pub fn power_used(&self) -> Power
pub fn energy_used(&self) -> Energy
pub fn resources(&self) -> BTreeSet<ResourceId>
pub fn renumber_resources(&mut self, table: &BTreeMap<ResourceId, ResourceId>) -> bool
pub fn step(&mut self, emit: impl FnMut(SimTime, Event)) -> Result<(), Error>
pub fn drive(
    &mut self,
    elapsed: std::time::Duration,
    emit: impl FnMut(SimTime, Event),
) -> Result<(), Error>
pub fn run_until(&mut self, target: SimTime, emit: impl FnMut(SimTime, Event)) -> Result<(), Error>

pub struct AlarmId(/* private */);

// impl AlarmId
pub fn number(self) -> u64

pub enum Alarm {
    Stock {
        place: InventoryId,
        resource: ResourceId,
        below: u64,
    },
    Battery {
        battery: BatteryId,
        below: Energy,
    },
}

// impl Alarm
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))

pub struct AlarmState {
    pub alarm: Alarm,
    pub low: bool,
}

pub struct StockGauge {
    pub balance: Balance,
    pub room: u64,
    pub entering: u128,
    pub leaving: u128,
}

// impl StockGauge
pub fn time_to_empty(&self) -> Option<SimDuration>
pub fn time_to_full(&self) -> Option<SimDuration>

pub struct ObserverId(/* private */);

// impl ObserverId
pub fn number(self) -> u64

pub enum Subject {
    Market(MarketId),
    Stock {
        place: InventoryId,
        resource: ResourceId,
    },
    Machine(MachineId),
}

pub enum Facts {
    Market(MarketView),
    Stock {
        total: u64,
        free: u64,
        room: u64,
    },
    Machine(Status),
}

pub struct Observation {
    pub observer: ObserverId,
    pub subject: Subject,
    pub sent: SimTime,
    pub received: SimTime,
    pub facts: Facts,
}

// impl Subject
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))

pub struct MarketId(/* private */);

// impl MarketId
pub fn number(self) -> u64

pub struct PriceStep {
    pub from: u64,
    pub price: u64,
}

pub struct Prices {
    pub buys: Vec<PriceStep>,
    pub sells: Vec<PriceStep>,
}

pub struct Market {
    pub place: InventoryId,
    pub resource: ResourceId,
    pub till: InventoryId,
    pub money: ResourceId,
    pub lot: NonZeroU64,
    pub prices: Prices,
}

pub enum Side {
    Sell,
    Buy,
}

pub struct Trade {
    pub market: MarketId,
    pub side: Side,
    pub amount: u64,
    pub limit: Option<u64>,
    pub goods: InventoryId,
    pub purse: InventoryId,
    pub whole: bool,
}

pub enum Shortfall {
    Stock,
    Room,
    Money,
    MoneyRoom,
    Price,
}

// impl Shortfall
pub fn key(self) -> &'static str

pub struct Quote {
    pub amount: u64,
    pub total: u64,
    pub shortfall: Option<Shortfall>,
}

pub struct MarketView {
    pub stock: u64,
    pub free: u64,
    pub room: u64,
    pub money: u64,
    pub money_room: u64,
    pub buys: Option<u64>,
    pub sells: Option<u64>,
}

// impl Prices
pub fn is_consistent(&self) -> bool

// impl Market
pub fn price(&self, side: Side, stock: u64) -> Option<u64>

pub struct SourceId(/* private */);

// impl SourceId
pub fn number(self) -> u64

pub struct Lot {
    pub resource: ResourceId,
    pub least: u64,
    pub most: u64,
    pub weight: u32,
}

pub struct Source {
    pub random: Random,
    pub shortest: SimDuration,
    pub longest: SimDuration,
    pub to: InventoryId,
    pub lots: Vec<Lot>,
}

pub struct SourceState {
    pub enabled: bool,
    pub next: Option<SimTime>,
}
```

## `simwright::resources`

```rust
pub const LOCALES: &[&str]

pub struct ResourceId(pub u64);

pub struct InventoryId(/* private */);

pub struct ReservationId(/* private */);

pub struct Line {
    pub inventory: InventoryId,
    pub resource: ResourceId,
    pub amount: u64,
}

// impl Line
pub const fn new(inventory: InventoryId, resource: ResourceId, amount: u64) -> Self

pub struct Balance {
    pub total: u64,
    pub reserved: u64,
    pub promised: u64,
    pub capacity: u64,
}

// impl Balance
pub fn free(&self) -> u64
pub fn room(&self) -> u64

pub struct Space {
    pub capacity: u64,
    pub used: u64,
}

// impl Space
pub fn free(&self) -> u64

pub enum Refusal {
    UnknownInventory(InventoryId),
    NotStored(InventoryId, ResourceId),
    AlreadyStored(InventoryId, ResourceId),
    UnknownReservation(ReservationId),
    ZeroAmount,
    SameInventory,
    NotEnoughStock {
        needed: Line,
        free: u64,
    },
    NotEnoughRoom {
        needed: Line,
        room: u64,
    },
    NotEnoughSpace {
        inventory: InventoryId,
        needed: u64,
        free: u64,
    },
    Overflow,
}

// impl Refusal
pub fn key(&self) -> &'static str
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))

pub struct Stores {
    // private fields
}

// impl Stores
pub fn add_inventory(&mut self) -> Result<InventoryId, Refusal>
pub fn open(
    &mut self,
    inventory: InventoryId,
    resource: ResourceId,
    capacity: u64,
    initial: u64,
) -> Result<(), Refusal>
pub fn set_capacity(
    &mut self,
    inventory: InventoryId,
    resource: ResourceId,
    capacity: u64,
) -> Result<(), Refusal>
pub fn limit_space(&mut self, inventory: InventoryId, capacity: u64) -> Result<(), Refusal>
pub fn set_unit_space(
    &mut self,
    inventory: InventoryId,
    resource: ResourceId,
    size: u64,
) -> Result<(), Refusal>
pub fn space(&self, inventory: InventoryId) -> Option<Space>
pub fn balance(&self, inventory: InventoryId, resource: ResourceId) -> Option<Balance>
pub fn pending(&self) -> usize
pub fn check(&self, inputs: &[Line], outputs: &[Line]) -> Result<(), Refusal>
pub fn reserve(&mut self, inputs: &[Line], outputs: &[Line]) -> Result<ReservationId, Refusal>
pub fn holds(&self, id: ReservationId, inputs: &[Line], outputs: &[Line]) -> bool
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))
pub fn complete(&mut self, id: ReservationId) -> Result<(), Refusal>
pub fn release(&mut self, id: ReservationId) -> Result<(), Refusal>
pub fn room_for(&self, inventory: InventoryId, resource: ResourceId) -> Option<u64>
pub fn deliver(&mut self, line: Line) -> u64
pub fn transfer(&mut self, from: Line, to: InventoryId) -> Result<(), Refusal>
pub fn transfer_all(&mut self, moves: &[(Line, InventoryId)]) -> Result<(), Refusal>
```

## `simwright::industry`

```rust
pub const LOCALES: &[&str]

pub struct Recipe {
    pub inputs: Vec<(ResourceId, u64)>,
    pub outputs: Vec<(ResourceId, u64)>,
    pub duration: SimDuration,
    pub power: Power,
    pub heat: Option<Power>,
}

pub struct Maintenance {
    pub limit: NonZeroU64,
    pub wear: u64,
    pub recipe: Recipe,
    pub repair: Option<Recipe>,
    pub from: InventoryId,
    pub to: InventoryId,
}

pub struct Wear {
    pub cycles: u64,
    pub limit: NonZeroU64,
}

pub struct MachineId(/* private */);

// impl MachineId
pub fn number(self) -> u64

pub enum Status {
    Ready,
    Running {
        since: SimTime,
        until: SimTime,
    },
    Maintenance {
        since: SimTime,
        until: SimTime,
    },
    Blocked(Blocked),
    Done,
    Stopped,
}

pub enum Blocked {
    Stores(Refusal),
    Power {
        needed: Power,
        free: Power,
    },
    Energy {
        needed: Energy,
        left: Energy,
    },
    Battery {
        needed: Energy,
        free: Energy,
    },
    Worn,
    Heat {
        heat: Energy,
        limit: Energy,
    },
    Overflow,
}

// impl Blocked
pub fn key(&self) -> &'static str

pub enum Change {
    Started(MachineId),
    Finished(MachineId),
    MaintenanceStarted(MachineId),
    MaintenanceFinished(MachineId),
    Blocked(MachineId, Blocked),
    Overheated(CircuitId),
    Cooled(CircuitId),
}

// impl Recipe
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))

// impl Maintenance
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))

pub struct Factory {
    // private fields
}

// impl Factory
pub fn add_machine(&mut self, recipe: Recipe, from: InventoryId, to: InventoryId) -> MachineId
pub fn set_recipe(&mut self, id: MachineId, recipe: Recipe, from: InventoryId, to: InventoryId) -> bool
pub fn set_maintenance(&mut self, id: MachineId, maintenance: Option<Maintenance>) -> Option<bool>
pub fn maintain(&mut self, id: MachineId) -> Option<bool>
pub fn wear(&self, id: MachineId) -> Option<Wear>
pub fn add_battery(&mut self, now: SimTime, battery: Battery) -> BatteryId
pub fn set_battery(&mut self, id: MachineId, battery: Option<BatteryId>) -> bool
pub fn set_recharge(&mut self, now: SimTime, id: BatteryId, power: Power) -> Option<bool>
pub fn set_recharge_priority(
    &mut self,
    now: SimTime,
    id: BatteryId,
    priority: Option<u32>,
) -> Option<bool>
pub fn set_battery_capacity(&mut self, now: SimTime, id: BatteryId, capacity: Energy) -> Option<Energy>
pub fn next_crossing(&self, now: SimTime, id: BatteryId, level: Energy) -> Option<SimTime>
pub fn stock_flows(&self, place: InventoryId, resource: ResourceId) -> (u128, u128)
pub fn battery(&self, now: SimTime, id: BatteryId) -> Option<BatteryState>
pub fn add_circuit(&mut self, now: SimTime, circuit: Circuit) -> Option<CircuitId>
pub fn set_circuit(&mut self, id: MachineId, link: Option<HeatLink>) -> bool
pub fn set_heat_load(&mut self, now: SimTime, id: CircuitId, power: Power) -> Option<bool>
pub fn set_cooling(&mut self, now: SimTime, id: CircuitId, cooling: Vec<CoolingStep>) -> Option<bool>
pub fn circuit(&self, now: SimTime, id: CircuitId) -> Option<CircuitState>
pub fn set_power_limit(&mut self, limit: Option<Power>) -> bool
pub fn set_energy_budget(&mut self, budget: Option<Energy>)
pub fn set_enabled(&mut self, id: MachineId, enabled: bool) -> Option<bool>
pub fn set_cycles(&mut self, id: MachineId, cycles: Option<u64>) -> bool
pub fn set_priority(&mut self, id: MachineId, priority: u32) -> Option<bool>
pub fn set_keep_inputs(&mut self, id: MachineId, keep: bool) -> Option<bool>
pub fn status(&self, id: MachineId) -> Option<Status>
pub fn power_used(&self) -> Power
pub fn energy_used(&self, now: SimTime) -> Energy
pub fn agrees_with(&self, now: SimTime, stores: &Stores) -> bool
pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId))
pub fn next_retry(&self) -> Option<SimTime>
pub fn next_alert(&self) -> Option<SimTime>
pub fn next_finish(&self) -> Option<SimTime>
pub fn finish_due(&mut self, now: SimTime, stores: &mut Stores) -> Vec<Change>
pub fn start_ready(&mut self, now: SimTime, stores: &mut Stores) -> Vec<Change>

pub struct BatteryId(/* private */);

// impl BatteryId
pub fn number(self) -> u64

pub struct Battery {
    pub capacity: Energy,
    pub charge: Energy,
    pub recharge: Power,
}

pub struct BatteryState {
    pub capacity: Energy,
    pub charge: Energy,
    pub reserved: Energy,
    pub recharge: Power,
    pub received: Power,
    pub drawn: Power,
    pub priority: Option<u32>,
}

// impl BatteryState
pub fn free(&self) -> Energy
pub fn time_to_empty(&self) -> Option<SimDuration>
pub fn time_to_full(&self) -> Option<SimDuration>

pub struct CircuitId(/* private */);

// impl CircuitId
pub fn number(self) -> u64

pub struct CoolingStep {
    pub from: Energy,
    pub power: Power,
}

pub struct Circuit {
    pub heat: Energy,
    pub load: Power,
    pub cooling: Vec<CoolingStep>,
    pub alert: Option<Energy>,
}

pub struct HeatLink {
    pub circuit: CircuitId,
    pub limit: Option<Energy>,
}

pub struct CircuitState {
    pub heat: Energy,
    pub load: Power,
    pub produced: Power,
    pub evacuated: Power,
    pub alert: Option<Energy>,
}

// impl CircuitState
pub fn is_hot(&self) -> bool

pub fn is_cooling(steps: &[CoolingStep]) -> bool
```

## `simwright::content`

```rust
pub mod reader;

pub const LOCALES: &[&str]

pub const SCHEMA_VERSION: u64

pub enum Measure {
    Count,
    Mass {
        quantum: Mass,
    },
}

pub struct Resource {
    pub key: String,
    pub unit: String,
    pub measure: Measure,
}

// impl Resource
pub fn amount_of(&self, mass: Mass) -> Option<u64>

pub struct Diagnostic {
    pub file: String,
    pub line: usize,
    pub path: String,
    pub problem: Problem,
}

pub enum Problem {
    Syntax(String),
    Missing,
    Unknown,
    Expected(&'static str),
    UnknownResource(String),
    NotFound(String),
    Duplicate {
        file: String,
        line: usize,
    },
}

// impl Problem
pub fn key(&self) -> &'static str

// impl Diagnostic
pub fn translate(&self, text: impl Fn(&str, &[(&str, &dyn fmt::Display)]) -> String) -> String

pub struct Catalog {
    // private fields
}

// impl Catalog
pub fn load<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Self, Vec<Diagnostic>>
pub fn resource_id(&self, key: &str) -> Option<ResourceId>
pub fn recipe(&self, key: &str) -> Option<&Recipe>
pub fn recipes(&self) -> impl Iterator<Item = (&str, &Recipe)>
pub fn resource(&self, id: ResourceId) -> Option<&Resource>
pub fn resources(&self) -> impl Iterator<Item = &Resource>
```

### `simwright::content::reader`

```rust
pub struct Reader<'a> {
    // private fields
}

// impl<'a> Reader<'a>
pub fn new(file: &'a str, text: &'a str, problems: &'a mut Vec<Diagnostic>) -> Self
pub fn file(&self) -> &str
pub fn root(&mut self) -> Option<DeTable<'a>>
pub fn report(&mut self, at: usize, path: &str, problem: Problem)
pub fn line(&self, at: usize) -> usize
pub fn tables<'t, 'i>(
    &mut self,
    parent: &'t DeTable<'i>,
    path: &str,
    name: &str,
) -> Vec<(usize, String, &'t DeTable<'i>)>
pub fn number<T>(
    &mut self,
    table: &DeTable<'_>,
    at: usize,
    path: &str,
    name: &str,
    convert: impl Fn(u64) -> Option<T>,
) -> Option<T>
pub fn integers<const N: usize>(
    &mut self,
    table: &DeTable<'_>,
    at: usize,
    path: &str,
    name: &str,
    expected: &'static str,
) -> Option<[i64; N]>
pub fn field<'t, 'i>(
    &mut self,
    table: &'t DeTable<'i>,
    at: usize,
    path: &str,
    name: &str,
) -> Option<&'t Spanned<DeValue<'i>>>
pub fn text(
    &mut self,
    table: &DeTable<'_>,
    at: usize,
    path: &str,
    name: &str,
    valid: fn(&str) -> bool,
    expected: &'static str,
) -> Option<String>
pub fn only(&mut self, table: &DeTable<'_>, path: &str, known: &[&str])

pub fn join(path: &str, name: &str) -> String

pub fn integer(value: &Spanned<DeValue<'_>>) -> Option<u64>

pub fn signed(value: &Spanned<DeValue<'_>>) -> Option<i64>

pub fn is_name(text: &str) -> bool

pub fn is_key(text: &str) -> bool
```

## `simwright::scenario`

```rust
pub const LOCALES: &[&str]

pub struct Names {
    pub inventories: BTreeMap<String, InventoryId>,
    pub machines: BTreeMap<String, MachineId>,
    pub batteries: BTreeMap<String, BatteryId>,
    pub circuits: BTreeMap<String, CircuitId>,
    pub sources: BTreeMap<String, SourceId>,
    pub markets: BTreeMap<String, MarketId>,
    pub observers: BTreeMap<String, ObserverId>,
    pub alarms: BTreeMap<String, AlarmId>,
}

pub struct Scenario {
    pub key: String,
    pub engine: Engine,
    pub names: Names,
}

// impl Scenario
pub fn load(file: &str, text: &str, catalog: &Catalog) -> Result<Self, Vec<Diagnostic>>
```

## `simwright::persistence`

```rust
pub const SCHEMA_VERSION: u64

pub const LOCALES: &[&str]

pub enum Error {
    Version(u64),
    Invalid(String),
    UnknownResource(String),
    ChangedResource(String),
    UnnamedResource(ResourceId),
    Write(String),
}

// impl Error
pub fn key(&self) -> &'static str

pub struct Loaded {
    pub engine: Engine,
    pub application: String,
}

pub fn save(engine: &Engine, catalog: &Catalog, application: &str) -> Result<String, Error>

pub fn load(text: &str, catalog: &Catalog) -> Result<Loaded, Error>

pub fn write_file(path: &Path, text: &str) -> io::Result<()>
```

## `simwright::replay`

```rust
pub const SCHEMA_VERSION: u64

pub const LOCALES: &[&str]

pub enum Request {
    Submit {
        at: SimTime,
        command: Command,
    },
    Schedule(SimTime),
    Cancel(AppointmentId),
    Advance,
    AddInventory,
    Open {
        inventory: InventoryId,
        resource: ResourceId,
        capacity: u64,
        initial: u64,
    },
    LimitSpace {
        inventory: InventoryId,
        capacity: u64,
    },
    SetUnitSpace {
        inventory: InventoryId,
        resource: ResourceId,
        size: u64,
    },
    SetCapacity {
        inventory: InventoryId,
        resource: ResourceId,
        capacity: u64,
    },
    AddMachine {
        recipe: Recipe,
        from: InventoryId,
        to: InventoryId,
    },
    AddBattery(Battery),
    SetBattery {
        machine: MachineId,
        battery: Option<BatteryId>,
    },
    SetRechargePriority {
        battery: BatteryId,
        priority: Option<u32>,
    },
    SetBatteryCapacity(BatteryId, Energy),
    AddAlarm(Alarm),
    SetAlarm(AlarmId, Alarm),
    AddObserver,
    Observe {
        observer: ObserverId,
        subject: Subject,
        delay: Option<SimDuration>,
    },
    AddMarket(Market),
    AddCircuit(Circuit),
    SetCircuit {
        machine: MachineId,
        link: Option<HeatLink>,
    },
    SetMaintenance {
        machine: MachineId,
        maintenance: Option<Maintenance>,
    },
    SetCycles {
        machine: MachineId,
        cycles: Option<u64>,
    },
    SetPriority(MachineId, u32),
    SetKeepInputs(MachineId, bool),
}

pub enum Answer {
    Submitted(Sequence),
    Scheduled(AppointmentId),
    Cancelled(bool),
    Refused(Error),
    Done,
    InventoryAdded(InventoryId),
    MachineAdded(MachineId),
    BatteryAdded(BatteryId),
    CircuitAdded(CircuitId),
    AlarmAdded(AlarmId),
    ObserverAdded(ObserverId),
    MarketAdded(MarketId),
    StockRefused(Refusal),
}

pub struct Entry {
    pub received: SimTime,
    pub request: Request,
    pub answer: Answer,
}

pub enum Divergence {
    Answer {
        index: usize,
        received: SimTime,
        expected: Answer,
        found: Answer,
    },
    Events {
        after: SimTime,
        until: SimTime,
    },
}

// impl Divergence
pub fn key(&self) -> &'static str

pub struct Journal {
    // private fields
}

// impl Journal
pub fn entries(&self) -> &[Entry]
pub fn date(&self) -> SimTime
pub fn replay(&self, emit: impl FnMut(SimTime, Event)) -> Result<Engine, Divergence>
pub fn replay_until(
    &self,
    date: SimTime,
    mut emit: impl FnMut(SimTime, Event),
) -> Result<Engine, Divergence>
pub fn first_difference(&self, other: &Self) -> Result<Option<SimTime>, Divergence>
pub fn save(&self, catalog: &Catalog) -> Result<String, FileError>
pub fn load(text: &str, catalog: &Catalog) -> Result<Self, FileError>

pub struct Recorder {
    // private fields
}

// impl Recorder
pub fn new(engine: Engine) -> Self
pub fn continue_from(engine: Engine, journal: Journal) -> Option<Self>
pub fn engine(&self) -> &Engine
pub fn journal(&self) -> &Journal
pub fn into_parts(self) -> (Engine, Journal)
pub fn submit(&mut self, at: SimTime, command: Command) -> Result<Sequence, Error>
pub fn schedule(&mut self, at: SimTime) -> Result<AppointmentId, Error>
pub fn cancel(&mut self, id: AppointmentId) -> bool
pub fn add_inventory(&mut self) -> Result<InventoryId, Refusal>
pub fn open(
    &mut self,
    inventory: InventoryId,
    resource: ResourceId,
    capacity: u64,
    initial: u64,
) -> Result<(), Refusal>
pub fn limit_space(&mut self, inventory: InventoryId, capacity: u64) -> Result<(), Refusal>
pub fn set_unit_space(
    &mut self,
    inventory: InventoryId,
    resource: ResourceId,
    size: u64,
) -> Result<(), Refusal>
pub fn set_capacity(
    &mut self,
    inventory: InventoryId,
    resource: ResourceId,
    capacity: u64,
) -> Result<(), Refusal>
pub fn add_machine(&mut self, recipe: Recipe, from: InventoryId, to: InventoryId) -> MachineId
pub fn add_battery(&mut self, battery: Battery) -> BatteryId
pub fn set_battery(&mut self, machine: MachineId, battery: Option<BatteryId>) -> Result<(), Error>
pub fn set_recharge_priority(&mut self, battery: BatteryId, priority: Option<u32>) -> Result<(), Error>
pub fn set_battery_capacity(&mut self, battery: BatteryId, capacity: Energy) -> Result<(), Error>
pub fn add_alarm(&mut self, alarm: Alarm) -> Result<AlarmId, Error>
pub fn set_alarm(&mut self, id: AlarmId, alarm: Alarm) -> Result<(), Error>
pub fn add_observer(&mut self) -> ObserverId
pub fn observe(
    &mut self,
    observer: ObserverId,
    subject: Subject,
    delay: Option<SimDuration>,
) -> Result<(), Error>
pub fn add_market(&mut self, market: Market) -> Result<MarketId, Error>
pub fn add_circuit(&mut self, circuit: Circuit) -> Result<CircuitId, Error>
pub fn set_circuit(&mut self, machine: MachineId, link: Option<HeatLink>) -> Result<(), Error>
pub fn set_maintenance(
    &mut self,
    machine: MachineId,
    maintenance: Option<Maintenance>,
) -> Result<(), Error>
pub fn set_cycles(&mut self, machine: MachineId, cycles: Option<u64>) -> Result<(), Error>
pub fn set_priority(&mut self, machine: MachineId, priority: u32) -> Result<(), Error>
pub fn set_keep_inputs(&mut self, machine: MachineId, keep: bool) -> Result<(), Error>
pub fn pause(&mut self)
pub fn resume(&mut self)
pub fn set_speed(&mut self, numerator: NonZeroU32, denominator: NonZeroU32)
pub fn step(&mut self, emit: impl FnMut(SimTime, Event)) -> Result<(), Error>
pub fn drive(&mut self, elapsed: Duration, emit: impl FnMut(SimTime, Event)) -> Result<(), Error>
pub fn run_until(&mut self, target: SimTime, emit: impl FnMut(SimTime, Event)) -> Result<(), Error>
```

## `simwright::units`

```rust
pub struct Mass(/* private */);

pub struct Power(/* private */);

pub struct Energy(/* private */);

// impl Mass
pub const fn from_milligrams(value: u64) -> Self
pub fn from_grams(value: u64) -> Option<Self>
pub fn from_kilograms(value: u64) -> Option<Self>
pub const fn milligrams(self) -> u64
pub fn checked_add(self, other: Self) -> Option<Self>
pub fn checked_sub(self, other: Self) -> Option<Self>
pub fn in_quanta(self, quantum: Self) -> Option<u64>

// impl Power
pub const fn from_milliwatts(value: u64) -> Self
pub fn from_watts(value: u64) -> Option<Self>
pub const fn milliwatts(self) -> u64
pub fn checked_add(self, other: Self) -> Option<Self>
pub fn checked_sub(self, other: Self) -> Option<Self>
pub fn during(self, duration: SimDuration) -> Energy
pub fn time_for(self, energy: Energy) -> Option<SimDuration>

// impl Energy
pub fn from_joules(value: u64) -> Self
pub const fn from_picojoules(value: u128) -> Self
pub const fn picojoules(self) -> u128
pub fn joules(self) -> (u128, u128)
pub fn checked_add(self, other: Self) -> Option<Self>
pub fn checked_sub(self, other: Self) -> Option<Self>
```

## `simwright::localization`

```rust
pub const SCHEMA_VERSION: i64

pub enum Error {
    Syntax(String),
    Field(String),
    Version(i64),
    Placeholder {
        locale: String,
        key: String,
    },
    DuplicateKey {
        locale: String,
        key: String,
    },
    MissingReference(String),
}

pub enum Problem {
    Missing {
        locale: String,
        key: String,
    },
    Unknown {
        locale: String,
        key: String,
    },
    Placeholders {
        locale: String,
        key: String,
    },
}

pub struct Translations {
    // private fields
}

// impl Translations
pub fn new<'a>(reference: &str, files: impl IntoIterator<Item = &'a str>) -> Result<Self, Error>
pub fn languages(&self) -> impl Iterator<Item = &str>
pub fn choose(&self, requested: &str) -> &str
pub fn text(&self, language: &str, key: &str, arguments: &[(&str, &dyn Display)]) -> String
pub fn problems(&self) -> Vec<Problem>

pub fn requested_language(
    arguments: impl IntoIterator<Item = String>,
    variable: impl Fn(&str) -> Option<String>,
) -> String
```

## `sim_core` (internal; its dates and durations are available in `simwright::engine`)

```rust
pub struct SimTime(pub u64);

pub struct SimDuration(/* private */);

// impl SimDuration
pub fn from_nanos(value: u64) -> Option<Self>
pub fn from_secs(value: u64) -> Option<Self>
pub fn nanos(self) -> u64

// impl SimTime
pub fn checked_add(self, duration: SimDuration) -> Option<Self>

pub enum Phase {
    Completion,
    Command,
    System,
    Start,
}

pub struct Sequence(/* private */);

// impl Sequence
pub fn number(self) -> u64

pub struct Key {
    pub at: SimTime,
    pub phase: Phase,
    pub priority: u32,
    pub id: u64,
    pub sequence: Sequence,
}

pub struct Scheduler<T> {
    // private fields
}

// impl<T> Scheduler<T>
pub fn schedule(
    &mut self,
    at: SimTime,
    phase: Phase,
    priority: u32,
    id: u64,
    action: T,
) -> Option<Sequence>
pub fn restore(next: u64, entries: impl IntoIterator<Item = (Key, T)>) -> Option<Self>
pub fn entries(&self) -> impl Iterator<Item = (&Key, &T)>
pub fn actions_mut(&mut self) -> impl Iterator<Item = &mut T>
pub fn next_sequence(&self) -> u64
pub fn next_date(&self) -> Option<SimTime>
pub fn pop_due(&mut self, target: SimTime) -> Option<(SimTime, Sequence, T)>

pub struct Random(/* private */);

// impl Random
pub const fn new(seed: u64) -> Self
pub fn named(seed: u64, name: &str) -> Self
pub fn next_number(&mut self) -> u64
pub fn between(&mut self, first: u64, second: u64) -> u64
```

# human-kernel

A Rust framework that keeps the business logic of a service in a small **kernel** that a person can read, and keeps everything else in a **shell** that only moves data. The compiler and a check tool enforce the split; a driver runs the kernel over SQLite.

- The kernel decides: what an event does to an entity, what it sends to others, what the outside sees. It has no I/O, no clock and no randomness.
- The shell transports: it turns requests and external results into events, hands them to the driver, runs commands the kernel gives back and returns contracts as responses. It makes no business decision.

Everything below is shown on the example in [`example/`](example/): a shop with orders and stock, with its own [`REQUIREMENTS.md`](example/REQUIREMENTS.md). It compiles, its scenarios pass, and `hk-check` reports nothing on it. Read it next to this file.

## Crates

| Crate | Used by | What it gives |
|---|---|---|
| `hk-core` | the kernel, as `hk` | type classes, keys, time, machines, decisions, commands, facts, marker attributes; the simulator under the `testing` feature |
| `hk-query` | the kernel | collections, columns and queries (lookups by a column) |
| `hk-macros` | through `hk` | `#[rule]` and `#[guard]`, which generate nothing |
| `hk-driver` | the shell | SQLite storage, steps, outbox, timers, executors, the "why" trace |
| `hk-check` | you, before you finish | what the compiler cannot check about a kernel and its shell |

## 1. The kernel crate

A kernel is a crate that depends on `hk-core` under the name `hk`; `hk-check` recognizes it by that. Every other crate of the workspace is a shell.

```toml
[dependencies]
hk = { package = "hk-core", path = "../../hk-core" }
hk-query = { path = "../../hk-query" }
serde = { version = "1", default-features = false, features = ["alloc", "derive"] }

[dev-dependencies]
hk = { package = "hk-core", path = "../../hk-core", features = ["testing"] }
```

The crate root (`example/kernel/src/lib.rs`):

```rust
#![no_std]
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic
)]

extern crate alloc;
```

No other dependencies, no `build.rs`, no `#[allow]` outside test code. Arithmetic is `checked_*` or `saturating_*`.

## 2. Kernel types

Every public type of a kernel is one of these kinds; `hk-check` reports any other (B3).

| Kind | How | Rules |
|---|---|---|
| Value | `impl Value for Amount {}` | A plain domain value. Private fields. `Clone` and `Copy` allowed. No public method returns a primitive. |
| Witness | `impl Witness for Reservation {}` | Proof that the kernel checked or decided something. Only the kernel makes one. No `Clone`, no `Copy`. |
| Obligation | `impl Obligation for Reservation {}` on top of `Witness` | A witness that must not be lost: keep it or hand it on, never skip it in a pattern. Once a state keeps it, a scenario invariant checks it (section 7). |
| Identity | `impl Identity for OrderTimer {}` | An identifier with no business meaning. Needs `Copy + Eq + Ord + Hash`. |
| Entity kind | `pub enum Customer {}` | Names a kind of entity in `Key<Customer>`. |
| Contract | `impl Contract for OrderList {}` | What the outside sees: public fields, built by a kernel function (section 6). |
| Command data | `impl Payload for Shipment {}` (it is a witness) | What a shell executor gets. Private fields, public getters. |

Besides these: the vocabulary of a machine (event, change, command, timer, rejection), its state, its row (section 5) and the error types of decoders.

Observing traits (`PartialEq`, `Debug`, `Ord`, `Hash`, `Display`) on values and witnesses exist only for tests: `#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]` (B5).

### Keys, IDs and time

- `Key<T>`: the key of an entity of kind `T`. `Id<T>`: an ID of something that is not an entity. The driver and the simulator issue both (`new_key()`, `new_id()`); a client sends one back as text, `Key::try_from("123")`. Both serialize as decimal strings.
- `EventUid`: the unique ID of an event. The driver drops an event whose UID it has already processed.
- `Instant` (seconds since the Unix epoch, UTC): `Instant::from_seconds`, `.seconds()`, `.saturating_add(duration)`. `Duration`: `Duration::seconds(n)`, `Duration::hours(n)`, `.as_seconds()`.

### Values and decoders

A value is made only by its decoder, a public function that checks the invariant and returns `Result<Self, E>`. It carries `#[rule]` (E4). Data from storage and from clients goes through the same decoder: `serde(try_from)` and a `TryFrom` that calls it (B4).

```rust
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "u64")]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct Amount(u64);
impl Value for Amount {}

pub enum AmountError {
    Zero,
}

impl AmountError {
    pub fn code(&self) -> &'static str {
        match self {
            AmountError::Zero => "zero_amount",
        }
    }
}

// `serde(try_from)` needs `Display` on the error.
impl core::fmt::Display for AmountError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.code())
    }
}

impl Amount {
    #[rule("R-ORD-1")]
    pub fn decode(cents: u64) -> Result<Self, AmountError> {
        match cents {
            0 => Err(AmountError::Zero),
            cents => Ok(Self(cents)),
        }
    }

    pub(crate) fn same_as(&self, other: &Amount) -> bool {
        self.0 == other.0
    }
}

// review: construction. Stored and incoming amounts pass the same check.
impl TryFrom<u64> for Amount {
    type Error = AmountError;

    fn try_from(cents: u64) -> Result<Self, AmountError> {
        Self::decode(cents)
    }
}
```

The kernel compares and reads values through `pub(crate)` methods. The shell never sees inside a value: it decodes a request into values and passes them on.

A witness that a decision makes derives `Deserialize` as it is. A witness that a public decoder makes is restored through `serde(try_from)` from its stored form, and that `TryFrom` calls the decoder too: a stored form may come from elsewhere.

## 3. Machines

An entity has a key and one machine. A machine is a type with two traits: `Machine`, its vocabulary, and `Lifecycle`, its decisions and applications (`example/kernel/src/order.rs`).

```rust
#[derive(Serialize, Deserialize)]
pub struct Order(pub(crate) State);

impl Machine for Order {
    type Key = Key<OrderKind>;
    type Event = OrderEvent;
    type Change = OrderChange;
    type Command = OrderCommand;
    type Timer = OrderTimer;
    type Rejection = OrderRejection;

    fn fired(timer: OrderTimer, _due: Instant) -> OrderEvent {
        TimerFired(timer)
    }
}
```

- `Event`: what happened outside, or what an actor asks for. The actor is part of the event.
- `Change`: what a decision records. One change per transition, carrying what the decision computed.
- `Command`: what the machine asks others to do (section 4).
- `Timer`: timer names, an `Identity`. Scheduling a name again replaces the timer.
- `Rejection`: why an event is refused. Give it `fn code(&self) -> &'static str`: the shell answers with the code.
- `fired(timer, due)`: how a fired timer comes back as an event. `due` is the time it was scheduled for.
- `needs(key, event)`: the facts an event needs (section 5). Without it, none.
- A machine without timers or rejections uses `hk::Never`: `type Timer = Never;` and `fn fired(timer: Never, _due: Instant) -> E { match timer {} }`.

The state is a private enum behind a public struct, so the shell cannot branch on it.

### Lifecycle

```rust
pub trait Lifecycle: Machine {
    fn decide_new(input: Input<Self>) -> Decision<Self>;   // the entity does not exist yet
    fn decide(&self, input: Input<Self>) -> Decision<Self>; // it exists
    fn created(change: Self::Change) -> Result<Self, InconsistentLog>;
    fn evolve(self, change: Self::Change) -> Result<Self, InconsistentLog>;
}
```

`Input<M>` has public fields: `uid`, `key`, `event`, `facts` and `now`, the step time. For an event the shell sends, the step time is the business time. A routed event arrives later than it was produced, so it carries its business time inside.

All rules are in `decide_new` and `decide`. `created` and `evolve` only apply a change: one `match`, no guards, no conditions, and at most one wildcard arm, the last one, `_ => Err(InconsistentLog)` (A5).

### Decisions

A decision starts with one of four builders:

| Builder | Meaning | Effects |
|---|---|---|
| `record(change)` | the state changes | may follow |
| `no_change()` | nothing changes, but something is sent | must follow (A3) |
| `ignore()` | the event is deliberately ignored | none |
| `reject(reason)` | the event is refused; the sender gets the reason | none |

Effects: `.emit(command)`, `.emit_each(commands)`, `.schedule(timer, at)`, `.cancel(timer)`. `.because("R-ORD-5")` names a rule the decision follows; call it once per rule. It changes nothing in the step: the rules go into the "why" trace (section 7), and `hk-check` checks each one against the requirements.

The form of a decision (checked by `hk-check`):

- The body of `decide` and `decide_new` is one `match`, and each arm ends with a builder. No `if`, `match` or loop inside an arm (A4).
- No wildcard at the state or event position: no `_ =>`, no `(_, Cancel)`, no binding that catches every state (A1). `Pay { .. }` and or-patterns over listed states are fine.
- An arm with a guard may bind the whole state, so a check that holds in every state is written once. A guard is only a call of a `#[guard]` function, possibly negated (A2).
- In `decide_new`, `no_change()` with effects sends them without creating the entity.

```rust
#[guard]
#[rule("R-ORD-4")]
fn owns(state: &State, actor: &Key<Customer>) -> bool {
    state.customer() == *actor
}

impl Lifecycle for Order {
    #[rule("R-ORD-1", "R-ORD-2", "R-ORD-3", "R-ORD-6", "R-ORD-7")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Place { customer, .. } if too_many_waiting(&input.facts, &customer) => {
                reject(OrderRejection::TooManyWaiting).because("R-ORD-7")
            }
            Place { customer, sku, amount } => {
                let reserve = OrderCommand::Reserve { order: input.key, sku: sku.clone() };
                record(OrderChange::Placed { customer, sku, amount })
                    .because("R-ORD-1")
                    .because("R-ORD-2")
                    .emit(reserve)
                    .schedule(OrderTimer::PaymentDue, input.now.saturating_add(PAYMENT_WINDOW))
                    .because("R-ORD-3")
            }
            // A unit for an order that does not exist goes back.
            Reserved(reservation) => no_change().because("R-ORD-6").emit(OrderCommand::Release(reservation)),
            Pay { .. } | Cancel { .. } => reject(OrderRejection::NoSuchOrder),
            OutOfStock | TimerFired(_) => ignore(),
        }
    }

    #[rule("R-ORD-2", "R-ORD-3", "R-ORD-4", "R-ORD-5", "R-ORD-6")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (state, Pay { actor, .. } | Cancel { actor }) if !owns(state, &actor) => {
                reject(OrderRejection::NotYours).because("R-ORD-4")
            }
            (AwaitingStock { .. }, Reserved(reservation)) => record(OrderChange::Reserved(Held::keep(reservation))),
            // ... one arm per (state, event) pair ...
            (Paid { .. } | Cancelled { .. } | Unavailable { .. }, TimerFired(OrderTimer::PaymentDue)) => ignore(),
        }
    }

    fn evolve(self, change: OrderChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (AwaitingStock { customer, sku, amount }, OrderChange::Reserved(held)) => {
                AwaitingPayment { customer, sku, amount, held }
            }
            // ... one arm per valid (state, change) pair ...
            _ => return Err(InconsistentLog),
        };
        Ok(Order(next))
    }
}
```

A timer firing that arrives after the state moved on is `ignore()`. A routed event or a timer firing must not be rejected: nobody waits for the answer, and the driver treats it as an error of the kernel.

## 4. Commands: routes and executors

`Dispatch` says where each command goes, in one exhaustive `match`, so the shell never branches on commands:

```rust
impl Dispatch for Order {
    #[rule("R-ORD-2", "R-ORD-5", "R-ORD-6")]
    fn dispatch(command: OrderCommand) -> Outgoing {
        match command {
            OrderCommand::Reserve { order, sku } => Outgoing::route_named::<Stock>(sku, StockEvent::Reserve { order }),
            OrderCommand::Release(reservation) => {
                Outgoing::route::<Stock>(reservation.stock(), StockEvent::Release(reservation))
            }
            OrderCommand::Ship(shipment) => Outgoing::execute(shipment),
        }
    }
}
```

- `Outgoing::route::<M>(key, event)`: an event for another entity. The driver delivers it through the outbox as a step of its own. Routes from one entity to another arrive in the order of the steps that produced them.
- `Outgoing::route_named::<M>(name, event)`: the same for a named entity (below).
- `Outgoing::execute(payload)`: data for the shell executor of that payload type. The payload is a witness with private fields and public getters (`Shipment::order()`, `Shipment::sku()`). It is the only data that leaves the kernel besides contracts.

There is no synchronous call between machines. Every command goes somewhere: there is no "nowhere" variant, so a command that would go nowhere should not exist.

### Named entities and resources

An entity addressed by a kernel value instead of a key the shell holds implements `Named` (`example/kernel/src/stock.rs`):

```rust
impl Named for Stock {
    type Name = Sku;
}
```

The driver keeps one key per name; the first event for a name goes to `decide_new`. Two names are the same when they serialize to the same bytes, so normalizing a value is the job of its decoder.

A rule over several entities that must hold under concurrency is kept by a resource entity: here the stock of an item, so two orders never take the same unit. The driver runs the steps of one entity one at a time. A parent whose end must reach all its children creates them through its own steps and keeps their keys.

## 5. Facts and queries

A query is a lookup in one collection by equality of one column, answered with rows in key order (`hk-query`). Counting, summing and filtering the answer are kernel code.

```rust
/// What queries see of an order.
#[derive(Serialize, Deserialize)]
pub struct OrderRow {
    pub(crate) customer: Key<Customer>,
    pub(crate) sku: Sku,
    pub(crate) status: Status,
    pub(crate) waiting: bool,
}

impl Indexed for Order {
    type Row = OrderRow;

    fn row(&self) -> Option<OrderRow> { /* None keeps the entity out of the collection */ }

    fn columns() -> Columns<OrderRow> {
        Columns::of(CUSTOMER) // .and(OTHER) for more
    }
}

pub const CUSTOMER: Column<OrderRow, Key<Customer>> = Column::new("customer", |row| row.customer);

#[rule("R-ORD-7", "R-ORD-8")]
pub fn orders_of(customer: Key<Customer>) -> Query<Order> {
    Query::by(CUSTOMER, customer)
}
```

A column holds a `Key`, an `Id` or a `bool`. A query by a column not listed in `columns()` is an error of the kernel. The answer is `Rows<M>`: `.iter()` gives `(key, &row)`, plus `.len()` and `.is_empty()`. Only the framework builds one.

An answer goes to a contract (`driver.answer(query)`, `sim.answer(query)`) or to a decision as a **fact**. The machine declares the queries an event needs; their parameters come from the key and the event, so the shell never picks a fact:

```rust
fn needs(_key: &Key<OrderKind>, event: &OrderEvent) -> Needs {
    match event {
        Place { customer, .. } => Needs::query(orders_of(*customer)),
        Reserved(_) | OutOfStock | Pay { .. } | Cancel { .. } | TimerFired(_) => Needs::nothing(),
    }
}

#[guard]
#[rule("R-ORD-7")]
fn too_many_waiting(facts: &Facts, customer: &Key<Customer>) -> bool {
    let rows = facts.get(&orders_of(*customer));
    rows.iter().filter(|(_, row)| row.waiting).count() >= MAX_WAITING
}
```

`Needs::query(q).and(other)` declares several. `input.facts.get(&query)` reads an answer by the same query; reading one that was not declared is an error of the kernel. Facts are bound to the event UID and recorded, so a replayed step gets the same facts. A fact is a snapshot taken before the step: two steps at once may both see the old answer, so a hard limit needs a resource entity, not a fact.

## 6. Contracts

A contract is what the outside sees: an immutable struct with public fields, built by a public kernel function with `#[rule]`. Formatting and grouping for display are done here, not in the shell (`example/kernel/src/view.rs`).

```rust
#[derive(Serialize)]
pub struct OrderList {
    pub orders: Vec<OrderLine>,
}
impl Contract for OrderList {}

#[derive(Serialize)]
pub struct OrderLine {
    pub order: Key<OrderKind>,
    pub sku: String,
    pub status: &'static str,
}

#[rule("R-ORD-8")]
pub fn order_list(rows: &Rows<Order>) -> OrderList { /* ... */ }
```

A contract is a snapshot: what an action does is still decided by a machine. The shell sends a contract as it is and does not branch on its fields (D7).

## 7. Scenarios: the simulator

Business scenarios are tests of the kernel on `hk::testing::Sim` (feature `testing`): several machines in memory, routes, timers and a clock the test moves. No database. Name each scenario after the rule it checks: `r_ord_2_placing_an_order_reserves_a_unit` covers R-ORD-2, and `r_acc_2_r_acc_3_...` covers two rules (`example/kernel/src/scenarios/mod.rs`).

| Call | What it does |
|---|---|
| `Sim::starting_at(instant)` | a new simulator; `sim.now()` is its time |
| `sim.new_key()`, `sim.new_id()` | keys and IDs, issued in a pseudo-random order |
| `sim.send::<M>(key, event)` | one step; `Result<(), M::Rejection>`. Routed events wait for `deliver_all` |
| `sim.accept::<M>(key, event)` | `send` that fails the test on a rejection |
| `sim.send_named::<M>(name, event)`, `sim.accept_named::<M>(..)` | the same for a named entity |
| `sim.deliver_all()` | delivers routed events until none are left; due timers fire first |
| `sim.advance_to(instant)` | moves the clock; due timers fire in order |
| `sim.delay_timers(duration)` | timers fire late from now on, as when the driver is behind |
| `sim.state::<M>(key)`, `sim.state_named::<M>(&name)` | `Option<&M>` |
| `sim.all::<M>()` | every entity of a machine, in key order |
| `sim.answer(query)` | the reference answer of a query over the current states |
| `sim.executed::<P>()` | command data handed to executors of `P` so far |
| `sim.invariant(name, fn(&Sim) -> bool)` | a check over all states, run whenever no routed events are left |
| `sim.trace()`, `sim.render_trace()`, `sim.trace_off()` | the "why" trace (below) |
| `hk::testing::local("2026-01-01 10:00", 3)` | an `Instant` from a local time at a fixed UTC offset |

```rust
fn world() -> Sim {
    let mut sim = Sim::starting_at(START);
    sim.invariant("R-ORD-6: every reserved unit is held by an order or shipped", reservations_kept);
    sim
}

#[test]
fn r_ord_5_paying_the_exact_amount_ships_the_order() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let customer = sim.new_key();
    let order = place(&mut sim, customer, "A-1", 500);
    sim.accept::<Order>(order, OrderEvent::Pay { actor: customer, paid: cents(500) });
    assert!(matches!(state(&sim, order), State::Paid { .. }));
    let shipped: Vec<(Key<OrderKind>, &str)> = sim.executed::<Shipment>().iter().map(|s| (s.order(), s.sku())).collect();
    assert_eq!(shipped, [(order, "A-1")]);
    assert_eq!(sim.trace().last().map(|step| step.rules.clone()), Some(Vec::from(["R-ORD-5"])));
}
```

An obligation kept in a state is out of the compiler's sight: an invariant checks it is not lost. The example's invariant counts the reserved units of each stock against the orders that hold or shipped them.

**The "why" trace.** The simulator records every step: time, machine, key, cause (`sent`, `routed`, `timer`), the builder (`Decided`), the rules from `because`, where commands went, timers set and cancelled. When the simulator fails a test (a rejection in `accept`, a broken invariant, a malformed decision), the message ends with the last steps:

```
invariant failed: R-ORD-6: every reserved unit is held by an order or shipped
last steps:
  2026-01-01 10:00 Stock 3b3ad1a3 sent: record because R-STK-1
  2026-01-01 10:00 Order 85b213b7 sent: record because R-ORD-1, R-ORD-2, R-ORD-3 -> Stock; schedule 1
  ...
```

## 8. The shell and the driver

The shell (`example/shell/src/lib.rs`) depends on the kernel, on `hk-driver` and, for `Key` and `Duration`, on `hk-core` under its own name, never as `hk`.

### Wiring

```rust
pub fn open(path: impl AsRef<Path>, clock: impl Clock, warehouse: Arc<dyn Warehouse>) -> Result<Driver, DriverError> {
    Driver::open(path, clock)
        .machine::<Order>("order")
        .named::<Stock>("stock")
        .indexed::<Order>()
        .executor::<Shipment>("ship", move |delivery| ship(warehouse.as_ref(), delivery))
        .trace()
        .start()
}
```

- `.machine::<M>(name)` and `.named::<M>(name)`: every machine. The name is stored in the database; renaming it orphans the stored entities.
- `.indexed::<M>()`: every machine that implements `Indexed`.
- `.executor::<P>(name, run)`: one executor per payload type, `Fn(Delivery<P>) -> Result<Reply, Retry>`.
- `.trace()`: also write the "why" trace of every step (off by default).
- `.start()`: creates the schema, checks the wiring, decodes every stored state through the kernel's decoders. Stored data that no longer decodes stops the start (`DriverError::Data`): it needs a migration.
- Clocks: `SystemClock`, or `ManualClock::starting_at(instant)` with `.advance_to(instant)` in tests; clones share one time.

### Handlers

A handler builds one event from decoded values and hands it to the driver. The request comes from an external service already parsed; values decode through their kernel decoders, keys and IDs as they are.

```rust
#[derive(Deserialize)]
pub struct PlaceRequest {
    pub request: String,
    pub customer: Key<Customer>,
    pub sku: Sku,
    pub amount: Amount,
}

pub fn place(driver: &Driver, request: PlaceRequest) -> Response<Key<OrderKind>> {
    let uid = driver.uid_of("place", &request.request);
    let order = driver.new_key();
    let event = OrderEvent::Place { customer: request.customer, sku: request.sku, amount: request.amount };
    match driver.send::<Order>(uid, order, event) {
        Ok(Sent::Done | Sent::Duplicate) => Response::Done(order),
        Ok(Sent::Rejected(reason)) => Response::Refused(reason.code()),
        Err(error) => Response::Failed(error.to_string()),
    }
}
```

| Call | What it does |
|---|---|
| `driver.send::<M>(uid, key, event)` | one step in one transaction: `Sent::Done`, `Sent::Rejected(reason)` or `Sent::Duplicate` |
| `driver.send_named::<M>(uid, name, event)` | the same for a named entity |
| `driver.uid_of(source, external_id)` | the UID of an external event: a repeated delivery gets the same UID and is dropped |
| `driver.new_uid()`, `driver.new_key()`, `driver.new_id()` | fresh UIDs, keys and IDs |
| `driver.now()` | the clock's time |
| `driver.state::<M>(key)`, `driver.state_named::<M>(&name)` | the committed state, for a contract function |
| `driver.answer(query)` | the answer of a query from stored rows, for a contract |
| `driver.run_steps()` | delivers routed events and fires due timers until none are left |
| `driver.run_commands()` | hands due commands to their executors |
| `driver.run_until_idle()` | both until neither has work: for tests |
| `driver.stuck()` | outbox entries and timers the driver stopped on |
| `driver.trace_of::<M>(key)` | the "why" trace of an entity: `Why { uid, at, decided, rules, commands }` |

The shell runs `run_steps` and `run_commands` from its own threads; the driver starts none. A `Driver` is `Send + Sync`; share it behind an `Arc`.

### Executors

```rust
fn ship(warehouse: &dyn Warehouse, delivery: Delivery<Shipment>) -> Result<Reply, Retry> {
    let shipment = delivery.payload();
    match warehouse.ship(shipment.order(), shipment.sku()) {
        Ok(()) => Ok(Reply::nothing()),
        Err(Unavailable) => Err(Retry { after: Duration::seconds(30) }),
    }
}
```

- `delivery.payload()` is the command data, `delivery.attempt()` the attempt number from 1.
- `Ok(Reply::to::<M>(key, event))` or `Ok(Reply::to_named::<M>(name, event))` reports the result as one event, committed together with closing the command. `Ok(Reply::nothing())` closes it with no event.
- `Err(Retry { after })` is a transient failure: the driver runs the executor again later. How many retries is the executor's budget. When it gives up, it replies with one event that carries the raw outcome; what the outcome means is decided by the kernel.
- A command reaches its executor at least once: executors are idempotent.

### What the driver guarantees

- A step is one SQLite transaction: the new state, its row, the step input, the outbox and the timers are stored together or not at all. Steps run one at a time.
- An event whose UID was already processed is dropped.
- An error of the kernel (a malformed decision, an inconsistent log, a panic, an undeclared fact, a rejected routed event) commits nothing: `DriverError::Kernel`.
- Routes arrive in the order of the steps that produced them, and a receiver's timers due by the time a routed event was produced fire before it.
- Every step input is recorded: event, facts, step time.

### What the shell may not do

`hk-check` reports each of these (section 9):

- no database crate and no SQL (D1); no `__driver` (D2);
- no deserializing of kernel types except values restored through their decoder and identifiers, no glob import from the kernel (D3);
- no `match` on variants of kernel types (D4): a rejection becomes a response through its `code()`;
- no choice of a kernel object: no `if` or `match` whose branch has a kernel object as its value, none that builds kernel objects in more than one branch, no `then`, `then_some`, `unwrap_or`, `unwrap_or_else`, `map_or`, `map_or_else` with a kernel object (D5). Build each event once from decoded values: `let v = decode(x)?;`, `let Some(v) = .. else { return .. };`. An adapter with several outcomes passes the raw outcome to a kernel decoder in one event;
- no serializing of kernel types except contracts, parts of command data with public fields and identifiers; the type of what is serialized must be visible (`let body: Body = ..`) (D6);
- no branching on fields of a contract (D7).

## 9. `hk-check`

```
cargo run -p hk-check -- [--requirements PATH] [--questions PATH] [--section TEXT].. [WORKSPACE]
```

`WORKSPACE` is a directory with a workspace or package manifest, or a directory whose subdirectories hold the crates; by default `.`. `REQUIREMENTS.md` and `QUESTIONS.md` next to it are read unless the flags name other files. `--section TEXT` limits the rule coverage to the rules defined under `##` headings that contain the text; give it several times.

Errors and warnings go to stderr, in the form of `rustc` errors, each with a `help` line. Exit code 1 means errors, 2 an unreadable workspace. Stdout gets:

- **Marks of the model**: every `PROPOSED-n` and `QUESTION-n` with its place, for the reviewer.
- **Wiring**: which shell function builds which kernel events for which machine, which executor runs on which command data, which machines are registered.
- **Rule coverage**: for each rule, how many kernel elements and scenarios name it. A rule with neither is a warning; a scenario named after a rule that is not in the requirements is an error.

```
Wiring:
  shell/src/lib.rs:31  machine Order as "order"
  shell/src/lib.rs:34  executor "ship" for Shipment: runs fn ship
  shell/src/lib.rs:67  fn place: builds OrderEvent::Place -> Order; sends to Order
Rule coverage (elements, scenarios):
  R-ORD-1    4    1
  R-ORD-2   12    3
```

The checks:

| Check | What it reports |
|---|---|
| A1 | a wildcard or a catch-all binding at the state or event position of a decision |
| A2 | a guard that is not a call of a `#[guard]` function |
| A3 | `no_change()` without effects |
| A4 | a decision whose body is not one `match`, an `if`, `match` or loop inside an arm, an arm that does not end with a builder |
| A5 | a condition, guard, second `match` or misplaced wildcard in `created` or `evolve` |
| B1 | `Clone`, `Copy` or another copying trait on a witness |
| B2 | `let _ =`, `drop` or `mem::forget` anywhere in a kernel; a pattern that skips (`_`, `..`) a field holding an obligation |
| B3 | a public type of none of the kinds of section 2 |
| B4 | a hand-written `Deserialize`; a type with a public constructor that deserializes without `serde(try_from)`; a `TryFrom` that does not call the constructor |
| B5 | a public field of a domain type; an observing trait outside tests; a public method that turns a value into a primitive |
| B6 | the crate setup of section 1: root attributes, `#[allow]`, `build.rs`, dependencies, `derive`s |
| D1–D7 | the shell, as listed in section 8 |
| E1 | a rule ID that is not in the requirements, a malformed one, a `because` without a string literal |
| E2 | a `PROPOSED-n` or `QUESTION-n` without its entry in `QUESTIONS.md` |
| E4 | no `#[rule]` on `decide`, `decide_new`, a public constructor of a domain type or a public free function |
| E5 | a comment that looks like a rule mark (`// R-ORD-2: ...`): use `.because` or `#[rule]` |

The tool reads code with `syn`, without types. It follows the types of local names itself (parameters, typed `let`, struct literals, constructors, functions with a declared return type, fields, getters); where it cannot see a type, D6 asks you to name it and D5, D7 stay silent. What it cannot check statically, the simulator and the driver catch at run time: a fact not declared in `needs`, a query by an unlisted column.

## 10. Rule marks

- `#[rule("R-ORD-2", ...)]` on `decide`, `decide_new`, guards, calculations, public constructors, queries, contract functions and `dispatch`.
- `.because("R-ORD-2")` on the builder in an arm of a decision. A comment is not a mark.
- A rule ID comes from the requirements. A missing rule is an entry `n` in `QUESTIONS.md` and the mark `PROPOSED-n` (you chose a behavior) or `QUESTION-n` (you could not choose).
- Marks generate nothing: the attributes expand to the item as written, and `because` only names rules for the trace.

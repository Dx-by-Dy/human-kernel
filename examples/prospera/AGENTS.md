# AGENTS.md: how to build this project

You are implementing `REQUIREMENTS.md` on top of the human-kernel framework. A human will review only the kernel, so every business decision must be in the kernel, and the kernel must be easy for a person to read. Readability for a human reviewer matters more than brevity or cleverness.

These rules are not style advice. Breaking them defeats the purpose of the project, even if the system works.

## 1. The one rule

Code that **observes** a domain value is business logic and belongs in the kernel. Observing means branching on a domain value, comparing it, computing from it, constructing it or changing state.

Code that only **transports** a domain value (moves, stores, serializes, passes it on without looking inside) is infrastructure and belongs in the shell.

Quick test: if a product owner would care when this condition or number changes, it is kernel code. Lengths, limits, durations, time zones, prices, permissions, which data goes to the model: all kernel.

## 2. Layout

```
Cargo.toml              # the workspace: add your two crates to `members`, change nothing else
framework/              # provided by the human-kernel project, do not edit (section 5)
  README.md             # the exact API
  example/              # a small kernel and shell on another domain (a shop)
examples/prospera/
  REQUIREMENTS.md
  AGENTS.md
  QUESTIONS.md          # you create it: missing rules and blockers (section 9)
  kernel/               # crate prospera-kernel: all business logic
    src/data/           # domain types, invariants, codecs
    src/machines/       # one module per machine: decide, evolve, guards, dispatch
    src/calc/           # pure calculations
    src/queries/        # queries of the kernel: lookups by a column
    src/contracts/      # what the kernel shows outside (section 3.8)
    src/scenarios/      # business scenario tests (section 7)
  shell/                # crate prospera-shell: HTTP, adapters, executors, wiring
```

Run every command from the root of the workspace.

## 3. Kernel rules

### 3.1 Crate setup

- `#![no_std]` with `extern crate alloc`, and `#![forbid(unsafe_code)]`.
- Allowed dependencies: `hk = { package = "hk-core", path = "../../../framework/hk-core" }`, `hk-query` from the same place, and `serde` with `default-features = false` and the features `alloc` and `derive`. Nothing else. The check tool knows the kernel by the name `hk`. If you need another crate, stop (section 9).
- No `build.rs`. No macros except those of the framework and the `derive`s listed in section 3.2.
- Deny these lints at the crate root and never `#[allow]` them in the kernel: `clippy::unwrap_used`, `clippy::expect_used`, `clippy::panic`, `clippy::indexing_slicing`, `clippy::arithmetic_side_effects`, `clippy::as_conversions`, `clippy::float_arithmetic`. Use checked arithmetic and return errors.
- No `static` with interior mutability, no atomics, no floats.
- No clock and no randomness. The step time is part of the step input (`input.now`). Business time (when the thing the event is about happened) and random values (tokens) arrive inside events.

### 3.2 Domain types

- Every kernel type implements one of the framework's marker traits. Values and witnesses are domain types; identity types are not:
  - `impl Value for T {}`: a plain value (`Money`, `Email`, `Sku`).
  - `impl Witness for T {}`: proof that something was checked or decided (a reservation, a validated plan). No `Clone`, no `Copy`. A witness is used at most once.
  - `impl Obligation for T {}` on top of `Witness`: a witness that must not be lost (a granted unit of the limit). Never bind it to `_`, never skip it with `..`, never `drop` it: keep it or hand it on. A decision sees the state by reference, so a state keeps an obligation as a value and builds the witness again when it hands it on. Then the compiler no longer sees it, so add a scenario invariant with `Sim::invariant` that checks it is not lost (section 7).
  - `impl Identity for T {}`: an identifier with no business meaning. Entity keys are `Key<T>`, IDs of things that are not entities are `Id<T>` (`Id<Message>`); the driver issues both, never build them from numbers. Never put meaning into an identifier (no prefixes, no encoded flags).
- Fields are private. The only public enums in the kernel are events, changes, commands, rejections, timers, errors of decoders and empty entity kinds (`pub enum User {}`). Wrap a state or an enum value in a struct so the shell cannot branch on its variants: `pub struct Order(pub(crate) State)`.
- Allowed `derive`s: `Clone`, `Copy` (never on witnesses), `Serialize`, `Deserialize`; on identity types also `PartialEq, Eq, PartialOrd, Ord, Hash, Debug`; on other types `#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]`. Write every other trait impl by hand and put a marker comment above it: `// review: transport`, `// review: construction` or `// review: observation`.
- Other observing traits (`Eq`, `Ord`, `Hash`, `Display`) on value and witness types exist only under `#[cfg(any(test, feature = "testing"))]`. Comparisons inside the kernel use `pub(crate)` methods. An error type of a decoder implements `Display` (`serde(try_from)` needs it) and `code()`.
- Use different types for different roles, so that swapping arguments does not compile (`Price` and `Discount`, not two `Money`).

### 3.3 Construction and codecs

- A domain value is created only by its decoder: a public kernel function with `#[rule]` that checks the invariants and returns `Result<T, E>` (`Amount::decode`). Lengths and formats from `REQUIREMENTS.md` are checked here, not in the shell. Each error has a `code()` the shell answers with.
- Every function that returns a type is a constructor of it, including impls of `Default`, `From` and `FromStr`. Do not implement those for witnesses. For values, each one is a constructor and gets a `// review: construction` marker.
- The driver stores kernel types with serde, so they `derive(Serialize, Deserialize)`. There is no public function that turns a domain value into primitives.
- A type with a decoder deserializes through it: `#[serde(try_from = "u64")]` and a `TryFrom<u64>` that calls the decoder. Data loaded from storage and data from clients pass the same checks. A witness made by a decoder does the same with its stored form: a private struct with `derive(Deserialize)` and a `TryFrom` that turns it into the decoder's input. A witness that only a decision makes derives `Deserialize` as it is.
- Command data (`impl Payload`) is a witness with private fields and public getters that return what the executor needs (an email address, an amount for the payment provider). The kernel builds it when it creates the command. This is the only way domain data leaves the kernel besides contracts, and the kernel decides exactly what goes out.

### 3.4 Machines

A machine is a type that implements the framework traits `Machine` (its vocabulary) and `Lifecycle` (its decisions and applications). The exact API is in `framework/README.md`.

```rust
pub struct Order(pub(crate) State);

impl Machine for Order {
    type Key = Key<OrderKind>;
    type Event = OrderEvent;
    type Change = OrderChange;
    type Command = OrderCommand;
    type Timer = OrderTimer;
    type Rejection = OrderRejection;
    fn fired(timer: OrderTimer, _due: Instant) -> OrderEvent { TimerFired(timer) }
}

impl Lifecycle for Order {
    // the first event, while the order does not exist yet
    #[rule("R-ORD-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> { match input.event { /* every event */ } }

    // rule IDs go on the function, and with `because` on the builders of the arms
    #[rule("R-ORD-2", "R-ORD-4")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (state, Pay { actor, .. }) if !owns(state, &actor) => reject(NotYours).because("R-ORD-4"),
            (AwaitingPayment { held, .. }, Pay { .. }) => record(OrderChange::Paid)
                .because("R-ORD-2")
                .emit(Ship(Shipment::of(held.release(input.key))))
                .cancel(PaymentDue),
            // one arm per (state, event) pair
        }
    }

    fn created(change: OrderChange) -> Result<Self, InconsistentLog> { /* match */ }

    fn evolve(self, change: OrderChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            // one arm per valid (state, change) pair
            _ => return Err(InconsistentLog),
        };
        Ok(Order(next))
    }
}
```

- `decide_new` and `decide` hold all the rules. `created` and `evolve` hold none: they only apply a change.
- Changes are narrow: one change per transition, named after what happened (`Paid`, `Cancelled`). A change carries the result the decision computed (`Counted(level)` with the new level), never a request to compute it in `evolve`.
- No wildcard at a state or event position. `(_, Cancel)` and `_ =>` are forbidden in `decide`. `Pay(_)` (ignoring a payload) is allowed. Or-patterns over listed states are allowed: `(Active(_) | Cancelling(_), Cancel)`.
- One exception: an arm with a guard may bind the whole state, so a check that applies in every state is written once: `(state, Pay { actor, .. } | Cancel { actor }) if !owns(state, &actor) => reject(NotYours)`.
- `evolve` and `created` may end with one `_ => Err(InconsistentLog)` arm.
- A guard is only a call to a `#[guard]` function, possibly negated: `if within_limit(s, &e)` or `if !within_limit(s, &e)`. No inline expressions in guards. Each arm ends with a builder; no `if`, `match` or loop inside an arm.
- `input` holds the event, its facts, the entity's key and the step time (`input.now`). For an event the shell sends directly the step time is the business time. A routed event arrives later than it was produced, so it carries its business time inside (a field of the event); use that for day boundaries and deadlines.
- A decision that changes nothing is a self-loop in one of three forms: `ignore()` (deliberately ignored), `reject(reason)` (refused; the driver returns the reason to whoever sent the event) or `no_change()` followed by effects. A bare empty decision and `no_change()` without effects are errors. A routed event or a timer firing has no sender, so it is never rejected.
- In `decide_new`, `no_change()` with effects sends the effects without creating the entity (for example, denying a request for a user that has no access yet).
- The actor is part of every event. Permission checks are guards (R-ADM, sessions owned by the user).
- Business timeouts (trial end, pending payment expiry, renewal, retries, reminders, waiting for a model answer) are timers. A timer is a separate effect of the decision, not a command: `.schedule(timer, at)` and `.cancel(timer)`. Scheduling the same timer again replaces it. The driver runs timers itself, and a firing comes back through `fired(timer, due)` as an event; `due` is the time it was scheduled for, `input.now` when it actually ran. A firing that arrives after the state moved on is `ignore()`. Put the ID of what the timer is about into the timer (`Deadline(Id<Thing>)`) and check it with a guard.
- A machine without timers or rejections uses `hk::Never`.
- Each rule from `REQUIREMENTS.md` should be visible as arms and guards. Prefer more explicit arms over clever shared code.

### 3.5 Event UIDs and facts

- Every event has a UID. The shell assigns it. For external notifications use the external ID (for a webhook, the provider's event ID), so that a repeated delivery has the same UID and the driver drops it.
- A machine declares the queries an event needs in `Machine::needs(key, event)`; parameters come from the entity's key and the event. The driver runs them before the step and passes the answers in `input.facts`. The decision reads an answer by the same query: `input.facts.get(&query)`. Reading a query not declared for the event is a kernel error.
- Facts are bound to the event UID and recorded, so a replayed step gets the same facts. The shell never decides which facts to fetch.
- A fact is a snapshot taken before the step: two steps at once may both see the old answer. A hard rule over several entities is held by a resource entity, and a cascade by a parent that creates its children (section 3.6), not by a fact.

### 3.6 Entities, keys and routes

- Every entity has a typed key `Key<T>` and exactly one machine.
- A resource shared by several entities is its own entity with its own machine. Example: the user's daily message limit (R-TAR-4, R-TAR-6) is an entity keyed by the user, not a query over messages. Its steps are serialized by the driver, which is what makes R-TAR-6 hold.
- A parent whose end must reach all its children (deleting a parent deletes everything it owns) is a resource entity too: children are created through the parent's own steps, the parent keeps their keys, sends a command to each of them when it ends, and refuses new children afterwards. A query for the children would miss a child created at the same moment.
- `Dispatch` says where each command goes, in one exhaustive `match` over commands: `Outgoing::route::<M>(key, event)` (an event for another entity), `Outgoing::route_named::<M>(name, event)` (for a named entity) or `Outgoing::execute(payload)` (data for a shell executor). Which entity a route targets is a business rule, so the kernel computes the target. The driver delivers routed events through the outbox as separate steps; there is no synchronous composition.
- An event for an entity that does not exist yet goes to its `decide_new`.
- An entity addressed by a value instead of a key the shell holds (the owner of a unique email, the record of an external payment ID) implements `Named` with that value as its name. Two names are the same when they serialize to the same bytes, so the decoder normalizes the value.

### 3.7 Queries and calculations

- A query is only a lookup in one collection by equality of one column, answered with rows in key order. Its answer goes to a contract or, as a fact, to a decision (section 3.5). Counts, sums and other calculations over the answer are kernel code with checked arithmetic. If a requirement needs a query the framework cannot express, stop (section 9).
- Calculations are pure functions from domain values to domain values (period end, progress percent, conversion). Put them in `calc/` and call them from `decide`.

### 3.8 Contracts

- What the outside sees (remaining trial time, used and remaining messages, session list grouped by date, progress percents, metrics) is produced by kernel functions as contracts: immutable transparent structs.
- Formatting and grouping for display are done in the kernel, never in the shell.
- A contract is a snapshot. The shell may decide what to show from it, but every action still goes through an event and the machine.

### 3.9 Rule IDs

- Every machine function, guard, calculation, decoder, query, contract function and `dispatch` carries `#[rule("R-...")]` with the IDs from `REQUIREMENTS.md` that it implements.
- An arm of a decision names its rules on its builder: `record(change).because("R-TAR-7")`, once per rule. The argument is a string literal. `because` changes nothing in the step; the IDs go into the "why" trace (section 7) and the check tool checks them.
- A comment is not a mark: `// R-TAR-7: ...` is an error. Explain in a comment without the ID, or put the ID at its end in parentheses.
- Never invent `R-...` rule IDs. Missing rules go to `QUESTIONS.md` and get a `PROPOSED-<n>` or `QUESTION-<n>` mark (section 9).

## 4. Shell rules

The shell turns the outside world into events, runs the commands it gets back, and stores what the driver tells it to store. It makes no business decisions.

- **No branching on domain values, state, commands or contract business fields.** Allowed branches are technical only: I/O errors, transient retries, pagination, parsing failures, token validity.
- **No checks on raw input.** Do not write `if req.text.len() > 4000` or `if req.amount != 24900` in a handler. Decode the request through the kernel codec and let the kernel reject it.
- **Handlers are thin:** parse the request (values deserialize through their kernel decoders, keys with `Key::try_from(&str)` or as they are) → build one event → `driver.send` → answer from `Sent`: a rejection becomes a response through its `code()`. Contracts go to the client as they are.
- **Event UIDs.** `driver.uid_of(source, external_id)` for anything with an ID of its own (a client's request ID, a webhook's event ID), so a repeated delivery is dropped; `driver.new_uid()` otherwise.
- **The shell never chooses an event.** No `if` or `match` whose branch has a kernel object as its value, none that builds kernel objects in more than one branch, no `then`, `then_some`, `unwrap_or`, `unwrap_or_else`, `map_or`, `map_or_else` with a kernel object. Build the event once from decoded values: `let v = decode(x)?;` or `let Some(v) = .. else { return .. };`.
- **One executor per command.** The framework dispatches commands. Do not `match` on commands in the shell. An executor reads the command data through its getters, calls the external service and must be idempotent. It answers `Ok(Reply::to::<M>(key, event))`, `Ok(Reply::nothing())` or `Err(Retry { after })`.
- **Adapters map 1:1.** An adapter turns an external result into one event without conditions: provider status `succeeded` → `PaymentSucceeded`, with the raw amount and currency in the event. The kernel checks the amount (R-SUB-10). An external service with several outcomes (a payment status) passes the raw outcome to a kernel decoder in one event, and a decision chooses; `match outcome { Ok(..) => EventA, Err(..) => EventB }` hides a rule.
- **Infrastructure retries** only for transient failures, within a short budget the business does not see: `Err(Retry { .. })` while `delivery.attempt()` is within the budget. When the executor gives up, it replies with one event carrying the raw failure. Business retries (R-SUB-7) are machine timers.
- **No serializing of kernel types**: no `serde_json::to_value`, `to_string`, `to_vec` and the like on kernel values, witnesses or command data. Contracts go out as they are; command data is read through its getters. Name the type of whatever the shell serializes (`let body: Body = ..`), so the check tool can see it is not a kernel type.
- **No branching on contract fields.** A contract goes to the client; what an action does is decided by an event and a machine.
- **State is written only by the driver.** No database crate and no SQL in the shell; queries come from the kernel.
- **No copies of rules "for UX".** If the client needs to know whether an action is possible, it comes from a contract.

## 5. Framework

`framework/` is provided by the human-kernel project: the kernel API `hk-core` (type classes, keys, time, machines, decisions, commands, facts, the attributes `#[rule]` and `#[guard]`, the simulator), the query layer `hk-query`, the driver `hk-driver` over SQLite and the check tool `hk-check`. `framework/README.md` describes the exact API. `framework/example/` shows all of it on a small shop with orders and stock: learn the form there. Its rules are not yours, and nothing of it belongs in this project.

Never edit `framework/`. If it is missing, does not compile, or lacks something you need, stop and write it in `QUESTIONS.md`. Do not write a replacement inside this project.

## 6. Driver behavior you can rely on

- A step takes an event with its UID and entity key. An event whose UID was already processed is dropped.
- The step loads the entity (or calls `decide_new` if it does not exist), answers the declared queries, runs the decision, applies the change with `created` or `evolve`, and stores the new state, its row, the effects and the step input in one transaction. An error of the kernel commits nothing.
- Steps run one at a time, so two steps of one entity never see the same state.
- Timers are run by the driver. Routed events are delivered through the outbox as separate steps, in the order of the steps that produced them.
- Before a routed event is delivered, the receiving entity's timers due at or before the step time that produced it fire first; a timer due at the same instant fires first too.
- Keys and IDs are issued by the driver and are unique.
- Commands are delivered at least once; the executor's reply is committed together with closing the command. Executors must be idempotent.
- Every step input (event, facts, step time) is recorded, so steps can be replayed.
- The shell calls `driver.run_steps()` and `driver.run_commands()` from its own threads; tests call `driver.run_until_idle()`.

## 7. Tests

- **Business scenarios** live in `kernel/src/scenarios/` and use the `testing` feature. A scenario is a sequence of events given to the machines, with the expected changes, commands, rejections and states after each step. No database, no network.
- An obligation kept in a state (a unit held by a message) is checked by a scenario invariant: `sim.invariant("R-TAR-5: ...", check)` with a function over all states. It runs whenever no routed events are left.
- Every rule ID has at least one scenario. Name scenarios after the rule: `r_sub_7_third_failed_retry_expires` covers R-SUB-7, `r_acc_2_r_acc_3_...` covers two. The check tool counts them and warns about a rule without a scenario; a scenario named after a rule that is not in `REQUIREMENTS.md` is an error. Cover the edges named in the rule: boundaries (exactly 10 messages, the 72nd hour, 00:00 Moscow time, January 31), duplicates, late timeouts, wrong actor.
- The simulator keeps a "why" trace of every step: `sim.trace()` and `sim.render_trace()` show which rules each decision named with `because`. When a scenario fails in the simulator, the message ends with the last steps.
- **Shell tests** cover the main HTTP flows with fakes and a controlled clock, including R-TAR-6 with two concurrent requests.
- Never weaken, skip or delete a test to make it pass. If a test contradicts the requirements, write it in `QUESTIONS.md`.

## 8. Before you finish

All of these must pass:

- `cargo build --workspace`
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo run -p hk-check -- --section "Stage 1" --section "Common rules" examples/prospera`: no errors and no rule coverage warnings. The checks are listed in section 9 of `framework/README.md`. Each error says what is wrong and what to do instead; fix the code, never the check. The tool also prints the `PROPOSED` and `QUESTION` marks, the wiring of the shell and the rule coverage.

Then report:

- a table of rule IDs and the kernel elements that implement them (compare it with the coverage the check tool prints);
- every place where you were unsure whether code is observation or transport;
- the contents of `QUESTIONS.md`.

## 9. When a rule is missing or a rule blocks you

Do not decide business behavior yourself, and do not work around these rules. Instead:

1. Write an entry in `QUESTIONS.md`: what is missing or what blocks you, which rule or requirement is involved, and what you would need.
2. If the missing case is a request from a user or an admin, implement the most restrictive behavior (`reject`) and mark it `QUESTION-<n>` with the entry number.
3. If the missing case is a fact that has already happened (a payment, a confirmation, a model answer), a calculation or a value, implement the behavior you propose and mark it `PROPOSED-<n>`. In the entry, describe your proposal, at least one alternative, and what the user will see under your proposal. Never drop a fact with `ignore()` because no rule covers it.
4. If the proposal needs a new kind of state or a change to the framework, stop and report.

Put the mark where rule IDs go: in `#[rule(...)]` on a function and in `because` on an arm, for example `.because("PROPOSED-2")`. The reviewer gets the list of all `PROPOSED` and `QUESTION` marks, so never leave a choice of your own without one.

Forbidden workarounds, even when they would make the code work:

- encoding a domain value to primitives or JSON and inspecting the result;
- using `Debug` or `Display` output for decisions;
- putting meaning into an identity type;
- handwritten SQL with business conditions;
- choosing between events in the shell or an adapter based on business conditions;
- validating input in handlers;
- adding `#[allow]`, editing lint settings, editing `framework/` or the root `Cargo.toml` beyond adding your two crates;
- moving a rule into the shell because the kernel API is inconvenient.

## 10. Language

All program output is in English: API messages, error messages, logs, emails, test names, comments.

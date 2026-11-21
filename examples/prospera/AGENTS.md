# AGENTS.md: how to build this project

You are implementing `REQUIREMENTS.md` on top of the human-kernel framework. A human will review only the kernel, so every business decision must be in the kernel, and the kernel must be easy for a person to read. Readability for a human reviewer matters more than brevity or cleverness.

These rules are not style advice. Breaking them defeats the purpose of the project, even if the system works.

## 1. The one rule

Code that **observes** a domain value is business logic and belongs in the kernel. Observing means branching on a domain value, comparing it, computing from it, constructing it or changing state.

Code that only **transports** a domain value (moves, stores, serializes, passes it on without looking inside) is infrastructure and belongs in the shell.

Quick test: if a product owner would care when this condition or number changes, it is kernel code. Lengths, limits, durations, time zones, prices, permissions, which data goes to the model: all kernel.

## 2. Layout

```
examples/prospera/
  REQUIREMENTS.md
  AGENTS.md
  QUESTIONS.md        # you create it: missing rules and blockers (section 9)
  kernel/             # crate prospera-kernel: all business logic
    src/data/         # domain types, invariants, codecs
    src/machines/     # one module per machine: decide, evolve, guards, routes
    src/calc/         # pure calculations
    src/queries/      # queries of the kernel: lookups by a column
    src/contracts/    # what the kernel shows outside (section 3.8)
    src/scenarios/    # business scenario tests (section 7)
  shell/              # crate prospera-shell: HTTP, storage, adapters, wiring
  ../../framework/    # provided by the human-kernel project, do not edit
```

## 3. Kernel rules

### 3.1 Crate setup

- `#![no_std]` with `extern crate alloc`, and `#![forbid(unsafe_code)]`.
- Allowed dependencies: the framework crate and `serde` with `default-features = false` and the `alloc` feature. Nothing else. If you need another crate, stop (section 9).
- No `build.rs`. No macros except those of the framework and the `derive`s listed in section 3.2.
- Deny these lints at the crate root and never `#[allow]` them in the kernel: `clippy::unwrap_used`, `clippy::expect_used`, `clippy::panic`, `clippy::indexing_slicing`, `clippy::arithmetic_side_effects`, `clippy::as_conversions`, `clippy::float_arithmetic`. Use checked arithmetic and return errors.
- No `static` with interior mutability, no atomics, no floats.
- No clock and no randomness. The step time is part of the step input (`input.now`). Business time (when the thing the event is about happened) and random values (tokens) arrive inside events.

### 3.2 Domain types

- Every kernel type implements one of the framework's marker traits. Values and witnesses are domain types; identity types are not:
  - `impl Value for T {}`: a plain value (`Money`, `Email`, `MessageText`).
  - `impl Witness for T {}`: proof that something was checked or decided (a command, a unit request, a validated plan). No `Clone`, no `Copy`. A witness is used at most once.
  - `impl Obligation for T {}` on top of `Witness`: a witness that must not be lost (a granted unit of the limit). Never bind it to `_`, never `drop` it: keep it or hand it on. Once it is kept in a state, the compiler no longer sees it, so add a scenario invariant with `Sim::invariant` that checks it is not lost (section 7).
  - `impl Identity for T {}`: an identifier with no business meaning. Entity keys are `Key<T>`, IDs of things that are not entities are `Id<T>` (`Id<Message>`); the driver issues both, never build them from numbers. Never put meaning into an identifier (no prefixes, no encoded flags).
- Fields are private. The only public enums in the kernel are events, changes, commands, rejections, timers and empty entity kinds (`pub enum User {}`). Wrap a state or an enum value in a struct so the shell cannot branch on its variants: `pub struct Access(pub(crate) State)`, `pub struct Sphere(Kind)`.
- Allowed `derive`s: on identity types `Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug`; on other kernel types `Clone, Copy` (never on witnesses), plus `#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]`. Write every other trait impl by hand and put a marker comment above it: `// review: transport`, `// review: construction` or `// review: observation`.
- Other observing traits (`Eq`, `Ord`, `Hash`, `Display`) on value and witness types exist only under `#[cfg(any(test, feature = "testing"))]`. Comparisons inside the kernel use `pub(crate)` methods.
- Use different types for different roles, so that swapping arguments does not compile (`Price` and `Discount`, not two `Money`).

### 3.3 Construction and codecs

- A domain value is created only by a kernel function that checks its invariants and returns `Result<T, E>`. Lengths and formats from `REQUIREMENTS.md` are checked here, not in the shell.
- Every function that returns a type is a constructor of it, including impls of `Default`, `From` and `FromStr`. Do not implement those for witnesses. For values, each one is a constructor and gets a `// review: construction` marker.
- Codecs are asymmetric:
  - Encoding: implement `Serialize` by hand (`// review: transport`). There is no public function that turns a domain value into primitives.
  - Decoding: a kernel function from a transport struct of primitives to the domain type, with the same invariant checks. Transport structs live in `data/` next to their codec and may use `derive(Deserialize)`.
- Data loaded from storage goes through the same decoding as untrusted input.
- Witnesses travel through the outbox, so they need decoders too. Put them in a `#[doc(hidden)] pub mod __driver` of the kernel. Only the driver calls them; the shell never does.
- Command data is a transparent struct of primitives that the kernel builds when it creates the command (an email address, an amount for the payment provider). This is the only way domain data leaves the kernel besides contracts, and the kernel decides exactly what goes out.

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
    fn fired(timer: OrderTimer) -> OrderEvent { TimerFired(timer) }
}

impl Lifecycle for Order {
    // the first event, while the order does not exist yet
    fn decide_new(input: Input<Self>) -> Decision<Self> { match input.event { /* every event */ } }

    // R-... labels go on the function and, as comments, on the arms
    #[rule("R-ORD-1", "R-ORD-2")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // R-ORD-2: payment within the deadline ships the order.
            (Pending(_), Pay(p)) if within_limit(&p) => record(PaymentAccepted(p))
                .emit(Ship(shipment(&p)))
                .cancel(PaymentTimeout),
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
- Changes are narrow: one change per transition, named after what happened (`TrialStarted`, `UnitReserved`). A change carries the result the decision computed (`UnitReserved(DailyUsage)`), never a request to compute it in `evolve`.
- No wildcard at a state or event position. `(_, Cancel)` and `_ =>` are forbidden in `decide`. `Pay(_)` (ignoring a payload) is allowed. Or-patterns over listed states are allowed: `(Active(_) | Cancelling(_), Cancel)`.
- One exception: an arm with a guard may bind the whole state, so a check that applies in every state is written once: `(state, SendMessage { actor, .. }) if !owned_by(state, &actor) => reject(NotYourSession)`.
- `evolve` and `created` may end with one `_ => Err(InconsistentLog)` arm.
- A guard is only a call to a `#[guard]` function, possibly negated: `if within_limit(s, &e)` or `if !within_limit(s, &e)`. No inline expressions in guards.
- `input` holds the event, its facts and the step time (`input.now`). For an event the shell sends directly the step time is the business time. A routed event arrives later than it was produced, so it carries its business time inside (`UnitRequest::sent_at`); use that for day boundaries and deadlines.
- A decision that changes nothing is a self-loop in one of three forms: `ignore()` (deliberately ignored), `reject(reason)` (refused; the driver returns the reason to whoever sent the event) or `no_change()` followed by effects. A bare empty decision and `no_change()` without effects are errors.
- In `decide_new`, `no_change()` with effects sends the effects without creating the entity (for example, denying a request for a user that has no access yet).
- The actor is part of every event. Permission checks are guards (R-ADM, sessions owned by the user).
- Business timeouts (trial end, pending payment expiry, renewal, retries, reminders, waiting for a model answer) are timers. A timer is a separate effect of the decision, not a command: `.schedule(timer, at)` and `.cancel(timer)`. Scheduling the same timer again replaces it. The driver runs timers itself, and a firing comes back as a `TimerFired` event. A firing that arrives after the state moved on is `ignore()`. Put the ID of what the timer is about into the timer (`AnswerDeadline(MessageId)`) and check it with a guard.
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
- A route turns a command of one machine into an event for another entity. Which entity it targets is a business rule, so the route computes the target key. A route is an exhaustive `match` over commands, with an explicit `none()` for commands that go nowhere. The driver delivers routed events through the outbox as separate steps; there is no synchronous composition.
- If an entity with the target key does not exist, the driver creates it in the initial state declared by the kernel.

### 3.7 Queries and calculations

- A query is only a lookup in one collection by equality of one column, answered with rows in key order. Its answer goes to a contract or, as a fact, to a decision (section 3.5). Counts, sums and other calculations over the answer are kernel code with checked arithmetic. If a requirement needs a query the framework cannot express, stop (section 9).
- Calculations are pure functions from domain values to domain values (period end, progress percent, conversion). Put them in `calc/` and call them from `decide`.

### 3.8 Contracts

- What the outside sees (remaining trial time, used and remaining messages, session list grouped by date, progress percents, metrics) is produced by kernel functions as contracts: immutable transparent structs.
- Formatting and grouping for display are done in the kernel, never in the shell.
- A contract is a snapshot. The shell may decide what to show from it, but every action still goes through an event and the machine.

### 3.9 Rule IDs

- Every machine function, guard, calculation, invariant and query carries `#[rule("R-...")]` with the IDs from `REQUIREMENTS.md` that it implements.
- Match arms cannot carry attributes, so each arm or group of arms gets a comment that starts with its IDs: `// R-TAR-7: the limit is used up until the end of that day.` The check tool reads these comments.
- Never invent `R-...` rule IDs. Missing rules go to `QUESTIONS.md` and get a `PROPOSED-<n>` or `QUESTION-<n>` mark (section 9).

## 4. Shell rules

The shell turns the outside world into events, runs the commands it gets back, and stores what the driver tells it to store. It makes no business decisions.

- **No branching on domain values, state, commands or contract business fields.** Allowed branches are technical only: I/O errors, transient retries, pagination, parsing failures, token validity.
- **No checks on raw input.** Do not write `if req.text.len() > 4000` or `if req.amount != 24900` in a handler. Decode the request through the kernel codec and let the kernel reject it.
- **Handlers are thin:** parse the request → kernel decoding → build an event → hand it to the driver → encode the response from the contract.
- **One executor per command.** The framework dispatches commands. Do not `match` on commands in the shell. An executor reads the command's transparent data, calls the external service and must be idempotent.
- **Adapters map 1:1.** An adapter turns an external result into an event without conditions: provider status `succeeded` → `PaymentSucceeded`, with the raw amount and currency in the event. The kernel checks the amount (R-SUB-10). An adapter that chooses between events based on business conditions hides a rule.
- **Infrastructure retries** only for transient failures, within a short budget the business does not see. When the adapter gives up, it reports a failure event. Business retries (R-SUB-7) are machine timeouts.
- **State is written only by the driver.** No `UPDATE` or `INSERT` of entity state outside it. No handwritten SQL that filters or aggregates business data; queries come from the kernel.
- **No copies of rules "for UX".** If the client needs to know whether an action is possible, it comes from a contract.

## 5. Framework

`framework/` is provided by the human-kernel project. It contains the marker traits (`Value`, `Witness`, `Obligation`, `Identity`), the machine traits (`Machine`, `Lifecycle`, `Dispatch`), the attributes `#[guard]` and `#[rule]`, the `Decision` builders, `Key<T>` and `Id<T>`, the simulator for scenarios, the query layer (lookups by a column) with its in-memory reference, the driver with the transactional outbox and timeouts, and the check tool. Its README describes the exact API.

Never edit `framework/`. If it is missing, does not compile, or lacks something you need, stop and write it in `QUESTIONS.md`. Do not write a replacement inside this project.

## 6. Driver behavior you can rely on

- A step takes an event with its UID and entity key. An event whose UID was already processed is dropped.
- The step loads the entity state (or the initial state if the entity does not exist), runs the declared queries, runs `decide`, applies the changes with `evolve`, and stores the new state with its version, the effects and the step input in one transaction.
- Timers are run by the driver. Routed events are delivered through the outbox as separate steps.
- Before a routed event is delivered, the receiving entity's timers due at or before the step time that produced it fire first; a timer due at the same instant fires first too.
- Keys and IDs are issued by the driver and are unique.
- Concurrent steps of one entity are serialized by version: on a conflict the driver retries the step on fresh state.
- Commands are delivered at least once. Executors must be idempotent.
- Every step input (event, facts, step time, random values) is recorded, so steps can be replayed.

## 7. Tests

- **Business scenarios** live in `kernel/src/scenarios/` and use the `testing` feature. A scenario is a sequence of events given to the machines, with the expected changes, commands, rejections and states after each step. No database, no network.
- An obligation kept in a state (a unit held by a message) is checked by a scenario invariant: `sim.invariant("R-TAR-5: ...", check)` with a function over all states. It runs whenever no routed events are left.
- Every rule ID has at least one scenario. Name scenarios after the rule: `r_sub_7_third_failed_retry_expires`. Cover the edges named in the rule: boundaries (exactly 10 messages, the 72nd hour, 00:00 Moscow time, January 31), duplicates, late timeouts, wrong actor.
- **Shell tests** cover the main HTTP flows with fakes and a controlled clock, including R-TAR-6 with two concurrent requests.
- Never weaken, skip or delete a test to make it pass. If a test contradicts the requirements, write it in `QUESTIONS.md`.

## 8. Before you finish

All of these must pass:

- `cargo build --workspace`
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- the framework check tool (see `framework/README.md`), which checks wildcards in machines, `no_change()` without effects, `Clone` and `Copy` on witnesses, dropped obligations, public enums, calls to `__driver` from the shell, and handwritten SQL. It also prints the list of `PROPOSED` and `QUESTION` marks.

Then report:

- a table of rule IDs and the kernel elements that implement them;
- every place where you were unsure whether code is observation or transport;
- the contents of `QUESTIONS.md`.

## 9. When a rule is missing or a rule blocks you

Do not decide business behavior yourself, and do not work around these rules. Instead:

1. Write an entry in `QUESTIONS.md`: what is missing or what blocks you, which rule or requirement is involved, and what you would need.
2. If the missing case is a request from a user or an admin, implement the most restrictive behavior (`reject`) and mark it `QUESTION-<n>` with the entry number.
3. If the missing case is a fact that has already happened (a payment, a confirmation, a model answer), a calculation or a value, implement the behavior you propose and mark it `PROPOSED-<n>`. In the entry, describe your proposal, at least one alternative, and what the user will see under your proposal. Never drop a fact with `ignore()` because no rule covers it.
4. If the proposal needs a new kind of state or a change to the framework, stop and report.

Put the mark where rule IDs go: in `#[rule(...)]` on a function and in the comment on a match arm, for example `// PROPOSED-2: ...`. The reviewer gets the list of all `PROPOSED` and `QUESTION` marks, so never leave a choice of your own without one.

Forbidden workarounds, even when they would make the code work:

- encoding a domain value to primitives or JSON and inspecting the result;
- using `Debug` or `Display` output for decisions;
- putting meaning into an identity type;
- handwritten SQL with business conditions;
- choosing between events in the shell or an adapter based on business conditions;
- validating input in handlers;
- adding `#[allow]`, editing lint settings, editing `framework/`;
- moving a rule into the shell because the kernel API is inconvenient.

## 10. Language

All program output is in English: API messages, error messages, logs, emails, test names, comments.

//! Imagined framework API for step 1 of the plan (D37, D38).
//!
//! Signatures only. Nothing here exists yet: the kernel sketch next to this file is
//! written against it to judge how a kernel reads before the framework is built.
//! Items marked "new in this sketch" are proposals that came up while writing it.

// ---- kernel type classes (D29, D38) -------------------------------------------

/// A plain domain value. `Clone` and `Copy` are allowed.
pub trait Value {}

/// Only the kernel creates it, so having one proves where it came from.
/// No `Clone`, no `Copy`. It may be dropped.
pub trait Witness {}

/// A witness that must not be lost (D41). Binding it to `_` or dropping it is
/// forbidden by `hk-check`; it has to be kept or handed on. Once it is kept in a
/// state, the compiler no longer tracks it: `Sim::invariant` checks it instead.
pub trait Obligation: Witness {}

/// An identifier with no business meaning.
pub trait Identity: Copy + Eq + Ord + core::hash::Hash {}

/// A typed entity key: `Key<User>` and `Key<ChatSession>` do not mix.
/// Issued by the driver; the shell cannot build one from a number (D44).
pub struct Key<T> { /* opaque */ }
impl<T> Identity for Key<T> {}

/// A typed identifier of something that is not an entity (a message). Issued by the
/// driver like a key, so the shell cannot create a duplicate (D44).
pub struct Id<T> { /* opaque */ }
impl<T> Identity for Id<T> {}

/// A unique event ID (D31). Facts are bound to it, repeats are dropped by it.
pub struct EventUid { /* opaque */ }

/// Seconds since the Unix epoch, UTC. Time is always an input (R-COM-3).
#[derive(Clone, Copy)]
pub struct Instant { /* i64 */ }
impl Instant {
    pub fn from_seconds(seconds: i64) -> Self;
    pub fn seconds(self) -> i64;
    pub fn saturating_add(self, duration: Duration) -> Self;
}

#[derive(Clone, Copy)]
pub struct Duration { /* i64 seconds */ }
impl Duration {
    pub const fn hours(hours: i64) -> Self;
    pub const fn seconds(seconds: i64) -> Self;
}

// ---- machines --------------------------------------------------------------------

/// The vocabulary of a machine.
pub trait Machine: Sized {
    type Key: Identity;
    /// Input of the machine. Must implement `Declares` to say which facts it needs.
    type Event: Declares;
    /// What a decision records. One change per transition (D24).
    type Change;
    /// What the machine asks others to do. Each command is a witness.
    type Command;
    /// Timer names. Scheduling a name again replaces the earlier timer (D38).
    type Timer: Identity;
    /// Why an event is refused. Goes back to whoever sent the event.
    type Rejection;

    /// How a fired timer comes back as an event.
    fn fired(timer: Self::Timer) -> Self::Event;
}

/// An event type declares the kernel queries it needs (D31). `()` means none.
pub trait Declares {
    type Facts;
}

/// The step input.
pub struct Input<M: Machine> {
    pub uid: EventUid,
    /// The entity the event is addressed to.
    pub key: M::Key,
    pub event: M::Event,
    pub facts: <M::Event as Declares>::Facts,
    /// Step time: when the driver runs the step (D43). For an event the shell sends
    /// directly it is also the business time. A routed event carries its business
    /// time inside, because it is delivered later than it was produced.
    pub now: Instant,
}

/// An entity that does not exist until its first change (D38).
pub trait Lifecycle: Machine {
    /// Decision while the entity does not exist yet. Effects of `no_change()` here go
    /// out without creating the entity (D40).
    fn decide_new(input: Input<Self>) -> Decision<Self>;
    /// Decision for an existing entity. All rules live in the two decide functions.
    fn decide(&self, input: Input<Self>) -> Decision<Self>;
    /// The entity from its first change. No rules here.
    fn created(change: Self::Change) -> Result<Self, InconsistentLog>;
    /// The next state. No rules here.
    fn evolve(self, change: Self::Change) -> Result<Self, InconsistentLog>;
}

/// A change that does not fit the state: the stored data is corrupt.
pub struct InconsistentLog;

// ---- decisions ---------------------------------------------------------------------

pub struct Decision<M: Machine> { /* change, effects, outcome */ }

/// Records a change.
pub fn record<M: Machine>(change: M::Change) -> Decision<M>;
/// Nothing changes, but effects follow (D40). Without effects it is an error.
pub fn no_change<M: Machine>() -> Decision<M>;
/// The event is deliberately ignored. No effects can follow.
pub fn ignore<M: Machine>() -> Decision<M>;
/// The event is refused with a reason. No effects can follow.
pub fn reject<M: Machine>(reason: M::Rejection) -> Decision<M>;

impl<M: Machine> Decision<M> {
    pub fn emit(self, command: M::Command) -> Self;
    pub fn schedule(self, timer: M::Timer, at: Instant) -> Self;
    pub fn cancel(self, timer: M::Timer) -> Self;
}

// ---- where commands go -------------------------------------------------------------

/// Where each command goes. The kernel writes this `match`, so the shell never
/// branches on commands.
pub trait Dispatch: Machine {
    fn dispatch(command: Self::Command) -> Outgoing;
}

/// Ordering guarantee of the driver (D43): before a routed event is delivered, the
/// receiving entity's timers due at or before the step time that produced the event
/// fire first. A timer due at the same instant fires first too.
pub struct Outgoing { /* opaque */ }
impl Outgoing {
    /// An event for the entity with this key, delivered through the outbox as its own step.
    pub fn route<M: Lifecycle>(to: M::Key, event: M::Event) -> Self;
    /// Data for the shell executor of this type.
    pub fn execute<P: Payload>(payload: P) -> Self;
}

/// Command data for an executor (D7). Fields are private with getters, so the shell
/// can read the data but cannot build it and call an executor on its own.
pub trait Payload: Witness {}

// ---- testing -----------------------------------------------------------------------

pub mod testing {
    /// Deterministic in-memory driver for business scenarios.
    pub struct Sim { /* entities, outbox, timers, clock */ }

    impl Sim {
        pub fn starting_at(now: Instant) -> Self;
        pub fn now(&self) -> Instant;
        pub fn new_key<T>(&mut self) -> Key<T>;
        pub fn new_id<T>(&mut self) -> Id<T>;
        /// A check over all states (D41). It runs whenever no routed events are left in
        /// the outbox, and a failure fails the test.
        pub fn invariant(&mut self, name: &'static str, holds: fn(&Sim) -> bool);
        /// All entities of one machine.
        pub fn all<M: Lifecycle>(&self) -> Vec<(M::Key, &M)>;
        /// Runs one step. Routed events stay in the outbox until `deliver_all`.
        pub fn send<M: Lifecycle>(&mut self, to: M::Key, event: M::Event) -> Result<(), M::Rejection>;
        /// Like `send`, and fails the test if the event is rejected.
        pub fn accept<M: Lifecycle>(&mut self, to: M::Key, event: M::Event);
        /// Delivers routed events until only commands for executors are left.
        pub fn deliver_all(&mut self);
        /// Moves the clock and fires due timers in order, delivering what follows.
        pub fn advance_to(&mut self, at: Instant);
        pub fn state<M: Lifecycle>(&self, key: M::Key) -> Option<&M>;
        /// Data handed to shell executors so far.
        pub fn executed<P: Payload>(&self) -> Vec<&P>;
    }

    /// An instant from a local time with an offset: `local("2026-11-20 10:00", 3)`.
    pub fn local(time: &str, offset_hours: i64) -> Instant;
}

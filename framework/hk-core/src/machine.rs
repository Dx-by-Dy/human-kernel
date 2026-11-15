//! Machines (D24, D38, D40).
//!
//! A machine is a kernel type that implements `Machine` for its vocabulary and
//! `Lifecycle` for its decisions and applications. All business rules of the machine
//! live in `decide_new` and `decide`; `created` and `evolve` hold none.

use crate::class::Identity;
use crate::decision::Decision;
use crate::ids::EventUid;
use crate::time::Instant;

/// The vocabulary of a machine.
pub trait Machine: Sized + 'static {
    /// The key of the entity the machine belongs to.
    type Key: Identity + 'static;
    /// Input of the machine: what happened outside, or what an actor asks for.
    type Event: Declares + 'static;
    /// What a decision records about the state. One change per transition.
    type Change: 'static;
    /// What the machine asks others to do. Where each command goes is `Dispatch`.
    type Command: 'static;
    /// Timer names. Scheduling a name again replaces the earlier timer.
    type Timer: Identity + 'static;
    /// Why an event is refused. It goes back to whoever sent the event.
    type Rejection: 'static;

    /// How a fired timer comes back as an event.
    fn fired(timer: Self::Timer) -> Self::Event;
}

/// An event type declares the facts it needs (D31). `()` means none.
///
/// Until `hk-query` exists (step 3 of D37), the simulator supports only `()`.
pub trait Declares {
    type Facts;
}

/// The step input: everything a decision may look at besides the state.
pub struct Input<M: Machine> {
    /// The event's unique ID; the facts are bound to it.
    pub uid: EventUid,
    /// The entity the event is addressed to.
    pub key: M::Key,
    pub event: M::Event,
    pub facts: <M::Event as Declares>::Facts,
    /// Step time: when the driver runs the step (D43). For an event the shell sends
    /// directly it is also the business time. A routed event is delivered later than it
    /// was produced, so it carries its business time inside.
    pub now: Instant,
}

/// An entity that does not exist until its first change.
pub trait Lifecycle: Machine {
    /// Decision while the entity does not exist yet. Effects after `no_change()` go out
    /// without creating the entity.
    fn decide_new(input: Input<Self>) -> Decision<Self>;

    /// Decision for an existing entity.
    fn decide(&self, input: Input<Self>) -> Decision<Self>;

    /// The entity from its first change. No rules here.
    fn created(change: Self::Change) -> Result<Self, InconsistentLog>;

    /// The state after a change. No rules here.
    fn evolve(self, change: Self::Change) -> Result<Self, InconsistentLog>;
}

/// A recorded change does not fit the state: the stored data is corrupt. The driver
/// does not commit such a step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InconsistentLog;

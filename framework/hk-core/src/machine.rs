//! Machines (D24, D38, D40).
//!
//! A machine is a kernel type that implements `Machine` for its vocabulary and
//! `Lifecycle` for its decisions and applications. All business rules of the machine
//! live in `decide_new` and `decide`; `created` and `evolve` hold none.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::class::{Identity, Value};
use crate::decision::Decision;
use crate::facts::{Facts, Needs};
use crate::ids::{EntityKey, EventUid};
use crate::time::Instant;

/// The vocabulary of a machine.
pub trait Machine: Sized + 'static {
    /// The key of the entity the machine belongs to: a `Key<T>` the driver issues.
    type Key: EntityKey + 'static;
    /// Input of the machine: what happened outside, or what an actor asks for.
    type Event: 'static;
    /// What a decision records about the state. One change per transition.
    type Change: 'static;
    /// What the machine asks others to do. Where each command goes is `Dispatch`.
    type Command: 'static;
    /// Timer names. Scheduling a name again replaces the earlier timer.
    type Timer: Identity + 'static;
    /// Why an event is refused. It goes back to whoever sent the event.
    type Rejection: 'static;

    /// How a fired timer comes back as an event. `due` is the time the timer was
    /// scheduled for: the business time of the firing (D43). The step time
    /// (`input.now`) is when the driver got to it, which may be later; the kernel may
    /// compare the two and refuse what came too late (D59, item 8).
    fn fired(timer: Self::Timer, due: Instant) -> Self::Event;

    /// The queries the driver answers before a step for this event (D31, D51). Their
    /// parameters come from the entity's key and the event, so the shell does not choose
    /// a fact. A machine whose events need nothing does not write this method.
    fn needs(_key: &Self::Key, _event: &Self::Event) -> Needs {
        Needs::nothing()
    }
}

/// An entity addressed by a kernel value instead of a key the shell holds: the owner
/// of a unique value, the record of an external ID (D51).
///
/// The driver keeps one key per name. The first event for a name finds no entity and
/// goes to `decide_new`; later events find it. Two names are the same name when they
/// serialize to the same bytes (`postcard`, D57), so normalizing the value (trimming,
/// lowercasing) is the job of its invariant. A float in a name is a mistake: `0.0` and
/// `-0.0` are equal but serialize differently.
///
/// This is how a value is unique across entities (D26): every claim of the value is a
/// step of one entity, and the driver runs its steps one at a time.
pub trait Named: Machine {
    type Name: Value + Serialize + 'static;
}

/// The step input: everything a decision may look at besides the state.
pub struct Input<M: Machine> {
    /// The event's unique ID; the facts are bound to it.
    pub uid: EventUid,
    /// The entity the event is addressed to.
    pub key: M::Key,
    pub event: M::Event,
    /// The answers to the queries `needs` declared for this event (D56). A snapshot
    /// taken before the step: a hard rule over several entities needs a resource entity
    /// instead (D26).
    pub facts: Facts,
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

/// For a machine that has no timers or never refuses: `type Timer = Never;`,
/// `type Rejection = Never;`. It has no values, so `fired` is `match timer {}`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Never {}
impl Identity for Never {}

/// So that a machine with `Never` timers can be stored. Nothing is ever written.
impl Serialize for Never {
    fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        match *self {}
    }
}

/// Stored data never holds a `Never`, so reading one is always an error.
impl<'de> Deserialize<'de> for Never {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(D::Error::custom("`Never` has no values"))
    }
}

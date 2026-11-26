//! Where commands go (D7, D19, D33).
//!
//! The kernel writes one exhaustive `match` over its commands in `Dispatch`, so the
//! shell never branches on commands. Each command either becomes an event for another
//! entity (a route) or data for a shell executor.

use alloc::boxed::Box;
use core::any::{Any, TypeId};

use crate::class::Witness;
use crate::ids::sealed::FromRaw;
use crate::machine::{Lifecycle, Machine, Named};

/// Where each command of a machine goes.
pub trait Dispatch: Machine {
    fn dispatch(command: Self::Command) -> Outgoing;
}

/// Command data for a shell executor (D7). Fields are private with getters, so the
/// shell can read the data but cannot build it and call an executor on its own.
pub trait Payload: Witness + 'static {}

/// Where one command goes.
pub struct Outgoing(pub(crate) Leaving);

impl Outgoing {
    /// An event for the entity with this key. It is delivered through the outbox as a
    /// step of its own (D19). Routes from one entity to another arrive in the order of
    /// the steps that produced them (D54).
    pub fn route<M: Lifecycle + Dispatch>(to: M::Key, event: M::Event) -> Self {
        Self(Leaving::Route(Route(Box::new(RouteTo::<M> { to, event }))))
    }

    /// An event for the named entity with this name (D51). Delivered like `route`.
    pub fn route_named<M: Named + Lifecycle + Dispatch>(to: M::Name, event: M::Event) -> Self {
        Self(Leaving::Route(Route(Box::new(RouteToName::<M> { to, event }))))
    }

    /// Data for the shell executor of this payload type.
    pub fn execute<P: Payload>(payload: P) -> Self {
        Self(Leaving::Execute(Box::new(payload)))
    }
}

/// A command after `Dispatch`, as a step hands it to the driver (D58). Types are erased
/// so that one outbox holds the commands of every machine; the driver serializes them
/// through what it registered for each type.
pub enum Leaving {
    /// An event for another entity.
    Route(Route),
    /// Data for the executor of its type: the payload, still typed inside `Any`.
    Execute(Box<dyn Any>),
}

/// A routed event together with its receiver.
pub struct Route(pub(crate) Box<dyn Routed>);

impl Route {
    /// The machine of the receiver.
    pub fn machine(&self) -> TypeId {
        self.0.machine()
    }

    /// The receiver and the event, still typed inside `Any`.
    pub fn into_parts(self) -> (To, Box<dyn Any>) {
        self.0.into_parts()
    }
}

/// The receiver of a routed event.
pub enum To {
    /// The raw key of the entity.
    Key(u128),
    /// The name of a named entity, still typed inside `Any` (`M::Name`).
    Name(Box<dyn Any>),
}

/// A routed event with the machine type erased.
pub(crate) trait Routed {
    fn machine(&self) -> TypeId;

    fn into_parts(self: Box<Self>) -> (To, Box<dyn Any>);

    #[cfg(feature = "testing")]
    fn deliver(self: Box<Self>, sim: &mut crate::testing::Sim);
}

struct RouteTo<M: Machine> {
    to: M::Key,
    event: M::Event,
}

impl<M: Lifecycle + Dispatch> Routed for RouteTo<M> {
    fn machine(&self) -> TypeId {
        TypeId::of::<M>()
    }

    fn into_parts(self: Box<Self>) -> (To, Box<dyn Any>) {
        (To::Key(self.to.to_raw()), Box::new(self.event))
    }

    #[cfg(feature = "testing")]
    fn deliver(self: Box<Self>, sim: &mut crate::testing::Sim) {
        sim.deliver_routed::<M>(self.to, self.event);
    }
}

struct RouteToName<M: Named> {
    to: M::Name,
    event: M::Event,
}

impl<M: Named + Lifecycle + Dispatch> Routed for RouteToName<M> {
    fn machine(&self) -> TypeId {
        TypeId::of::<M>()
    }

    fn into_parts(self: Box<Self>) -> (To, Box<dyn Any>) {
        (To::Name(Box::new(self.to)), Box::new(self.event))
    }

    #[cfg(feature = "testing")]
    fn deliver(self: Box<Self>, sim: &mut crate::testing::Sim) {
        sim.deliver_named::<M>(self.to, self.event);
    }
}

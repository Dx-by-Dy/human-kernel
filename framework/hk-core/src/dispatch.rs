//! Where commands go (D7, D19, D33).
//!
//! The kernel writes one exhaustive `match` over its commands in `Dispatch`, so the
//! shell never branches on commands. Each command either becomes an event for another
//! entity (a route) or data for a shell executor.

use alloc::boxed::Box;
use core::any::Any;

use crate::class::Witness;
use crate::machine::{Lifecycle, Machine, Named};

/// Where each command of a machine goes.
pub trait Dispatch: Machine {
    fn dispatch(command: Self::Command) -> Outgoing;
}

/// Command data for a shell executor (D7). Fields are private with getters, so the
/// shell can read the data but cannot build it and call an executor on its own.
pub trait Payload: Witness + 'static {}

/// Where one command goes.
pub struct Outgoing(pub(crate) Target);

pub(crate) enum Target {
    Route(Box<dyn Routed>),
    Execute(Box<dyn Any>),
}

impl Outgoing {
    /// An event for the entity with this key. It is delivered through the outbox as a
    /// step of its own (D19). Routes from one entity to another arrive in the order of
    /// the steps that produced them (D54).
    pub fn route<M: Lifecycle + Dispatch>(to: M::Key, event: M::Event) -> Self {
        Self(Target::Route(Box::new(RouteTo::<M> { to, event })))
    }

    /// An event for the named entity with this name (D51). Delivered like `route`.
    pub fn route_named<M: Named + Lifecycle + Dispatch>(to: M::Name, event: M::Event) -> Self {
        Self(Target::Route(Box::new(RouteToName::<M> { to, event })))
    }

    /// Data for the shell executor of this payload type.
    pub fn execute<P: Payload>(payload: P) -> Self {
        Self(Target::Execute(Box::new(payload)))
    }
}

/// A routed event together with its receiver, with the machine type erased, so that
/// one outbox holds events for all machines.
pub(crate) trait Routed {
    #[cfg(feature = "testing")]
    fn deliver(self: Box<Self>, sim: &mut crate::testing::Sim);
}

struct RouteTo<M: Machine> {
    to: M::Key,
    event: M::Event,
}

impl<M: Lifecycle + Dispatch> Routed for RouteTo<M> {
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
    #[cfg(feature = "testing")]
    fn deliver(self: Box<Self>, sim: &mut crate::testing::Sim) {
        sim.deliver_named::<M>(self.to, self.event);
    }
}

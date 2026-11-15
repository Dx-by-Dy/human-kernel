//! Where commands go (D7, D19, D33).
//!
//! The kernel writes one exhaustive `match` over its commands in `Dispatch`, so the
//! shell never branches on commands. Each command either becomes an event for another
//! entity (a route) or data for a shell executor.

use alloc::boxed::Box;
use core::any::Any;

use crate::class::Witness;
use crate::machine::{Declares, Lifecycle, Machine};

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
    /// step of its own (D19).
    ///
    /// Until `hk-query` exists (step 3 of D37), routed events cannot declare facts.
    pub fn route<M>(to: M::Key, event: M::Event) -> Self
    where
        M: Lifecycle + Dispatch,
        M::Event: Declares<Facts = ()>,
    {
        Self(Target::Route(Box::new(RouteTo::<M> { to, event })))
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

impl<M> Routed for RouteTo<M>
where
    M: Lifecycle + Dispatch,
    M::Event: Declares<Facts = ()>,
{
    #[cfg(feature = "testing")]
    fn deliver(self: Box<Self>, sim: &mut crate::testing::Sim) {
        sim.deliver_routed::<M>(self.to, self.event);
    }
}

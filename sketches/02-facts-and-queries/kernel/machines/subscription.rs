//! A stand-in for the subscription machine, which is not in this sketch. It only keeps
//! the payment notices it receives, so that scenarios see what reaches it (R-SUB-9).
//! It holds no rules: what a notice means for the subscription (R-SUB-4, R-SUB-10,
//! R-SUB-13) is the real machine's job.

use alloc::vec::Vec;
use hk::{Decision, Dispatch, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, Outgoing, record};
use serde::{Deserialize, Serialize};

use crate::data::keys::User;
use crate::data::payment::PaymentNotice;

#[derive(Serialize, Deserialize)]
pub struct Subscription(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    /// The notices received so far, in order.
    Notified(Vec<PaymentNotice>),
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum SubscriptionEvent {
    /// Routed from the payment record, once per payment (R-SUB-9).
    PaymentReported(PaymentNotice),
}
use SubscriptionEvent::*;

pub enum SubscriptionChange {
    Received(PaymentNotice),
}
use SubscriptionChange::*;

impl Machine for Subscription {
    type Key = Key<User>;
    type Event = SubscriptionEvent;
    type Change = SubscriptionChange;
    type Command = Never;
    type Timer = Never;
    type Rejection = Never;

    fn fired(timer: Never, _due: Instant) -> SubscriptionEvent {
        match timer {}
    }
}

impl Lifecycle for Subscription {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            PaymentReported(notice) => record(Received(notice)),
        }
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (Notified(_), PaymentReported(notice)) => record(Received(notice)),
        }
    }

    fn created(change: SubscriptionChange) -> Result<Self, InconsistentLog> {
        match change {
            Received(notice) => Ok(Subscription(Notified(alloc::vec![notice]))),
        }
    }

    fn evolve(self, change: SubscriptionChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Notified(mut notices), Received(notice)) => {
                notices.push(notice);
                Notified(notices)
            }
        };
        Ok(Subscription(next))
    }
}

impl Dispatch for Subscription {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
    }
}

//! The record of a payment at the provider (R-SUB-9): finds the payer for a webhook and
//! passes each payment on once.
//!
//! A named entity: its name is the provider's payment ID, so a webhook needs no query
//! to find the payment, and two copies of one webhook are steps of one entity.
//!
//! ```text
//!   (absent) --Created--> Pending --Reported--> Notified --Reported--> ignored
//!   (absent) --Reported--> ignored: unknown payment ID (QUESTION-4)
//! ```

use hk::{Decision, Dispatch, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Named, Never, Outgoing};
use hk::{ignore, record, rule};
use serde::{Deserialize, Serialize};

use crate::data::keys::ExternalPayment;
use crate::data::payment::{PaymentNotice, PaymentOrder, PaymentReport, ProviderPaymentId};
use crate::machines::subscription::{Subscription, SubscriptionEvent};

#[derive(Serialize, Deserialize)]
pub struct Payment(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    /// Created at the provider, no webhook yet.
    Pending(PaymentOrder),
    /// A webhook was passed on. Later ones are repeats.
    Notified,
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum PaymentEvent {
    /// The executor created the payment at the provider and got its ID.
    Created(PaymentOrder),
    /// A webhook came for this payment ID.
    Reported(PaymentReport),
}
use PaymentEvent::*;

pub enum PaymentChange {
    Opened(PaymentOrder),
    Passed,
}
use PaymentChange::*;

pub enum PaymentCommand {
    Notify(PaymentNotice),
}
use PaymentCommand::*;

impl Machine for Payment {
    type Key = Key<ExternalPayment>;
    type Event = PaymentEvent;
    type Change = PaymentChange;
    type Command = PaymentCommand;
    type Timer = Never;
    type Rejection = Never;

    fn fired(timer: Never, _due: Instant) -> PaymentEvent {
        match timer {}
    }
}

impl Named for Payment {
    type Name = ProviderPaymentId;
}

impl Lifecycle for Payment {
    #[rule("R-SUB-9", "QUESTION-4")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Created(order) => record(Opened(order)),
            // A webhook for an unknown payment ID is ignored; the input log keeps it.
            // A webhook that overtakes `Created` is lost the same way.
            Reported(_) => ignore().because("R-SUB-9").because("QUESTION-4"),
        }
    }

    #[rule("R-SUB-9")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // The executor may report the same payment twice: delivery is at least once.
            (Pending(_) | Notified, Created(_)) => ignore(),
            // The first webhook goes to the payer's subscription, which judges it.
            (Pending(order), Reported(report)) => {
                record(Passed).because("R-SUB-9").emit(Notify(PaymentNotice::new(order, report)))
            }
            // A repeated webhook for a processed payment is ignored.
            (Notified, Reported(_)) => ignore().because("R-SUB-9"),
        }
    }

    fn created(change: PaymentChange) -> Result<Self, InconsistentLog> {
        match change {
            Opened(order) => Ok(Payment(Pending(order))),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: PaymentChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Pending(_), Passed) => Notified,
            _ => return Err(InconsistentLog),
        };
        Ok(Payment(next))
    }
}

impl Dispatch for Payment {
    fn dispatch(command: PaymentCommand) -> Outgoing {
        match command {
            Notify(notice) => {
                Outgoing::route::<Subscription>(notice.payer(), SubscriptionEvent::PaymentReported(notice))
            }
        }
    }
}

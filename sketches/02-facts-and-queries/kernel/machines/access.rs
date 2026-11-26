//! The access machine: which regime the user is in and the daily limit.
//!
//! One per user, created by email confirmation. It is a resource entity (D26): every
//! session of the user asks it for a unit before a message goes further, and the driver
//! runs these requests one at a time, which is what makes R-TAR-6 hold.
//!
//! ```text
//!   (absent) --SubscriptionStarted--> Subscribed   (notice overtook the confirmation)
//!   (absent) --EmailConfirmed--> Trial --TrialEnd timer--> Free
//!                                  |                        ^  |
//!                                  +--SubscriptionStarted-->|  |
//!                                            Subscribed <---+--+
//!                                            Subscribed --SubscriptionEnded--> Free
//! ```

use hk::{
    Decision, Identity, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, guard, ignore, no_change, record,
    rule,
};
use serde::{Deserialize, Serialize};

use crate::calc::tariff::{DAILY_LIMIT, trial_end};
use crate::data::keys::{MessageId, User};
use crate::data::notices::{Confirmation, SubscriptionNotice};
use crate::data::time::MoscowDate;
use crate::data::units::{Denial, Grant, UnitRelease, UnitRequest};
use crate::data::usage::DailyUsage;

#[derive(Serialize, Deserialize)]
pub struct Access(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    /// Unlimited messages until `ends_at` (R-TAR-1).
    Trial { ends_at: Instant },
    /// Unlimited messages while a subscription is active (R-SUB-1).
    Subscribed,
    /// 10 messages per Moscow calendar day (R-TAR-2).
    Free(DailyUsage),
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum AccessEvent {
    /// The user confirmed their email. Routed from the account machine.
    EmailConfirmed(Confirmation),
    /// A subscription became active. Routed from the subscription machine.
    SubscriptionStarted(SubscriptionNotice),
    /// A subscription ended. Routed from the subscription machine.
    SubscriptionEnded(SubscriptionNotice),
    /// A session asks for a unit for a message.
    UnitRequested(UnitRequest),
    /// A session gives a unit back.
    UnitReleased(UnitRelease),
    TimerFired(AccessTimer),
}
use AccessEvent::*;

pub enum AccessChange {
    TrialStarted {
        ends_at: Instant,
    },
    TrialEnded,
    SubscriptionBegan,
    SubscriptionLapsed,
    /// Carries the usage already computed by the decision (README, finding 8).
    UnitReserved(DailyUsage),
    UnitReturned(DailyUsage),
}
use AccessChange::*;

pub enum AccessCommand {
    GrantUnit(Grant),
    DenyUnit(Denial),
}
use AccessCommand::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AccessTimer {
    TrialEnd,
}
impl Identity for AccessTimer {}
use AccessTimer::*;

/// The access machine never refuses an event: it answers sessions with commands.
#[derive(Serialize, Deserialize)]
pub enum Never {}

impl Machine for Access {
    type Key = Key<User>;
    type Event = AccessEvent;
    type Change = AccessChange;
    type Command = AccessCommand;
    type Timer = AccessTimer;
    type Rejection = Never;

    fn fired(timer: AccessTimer, _due: Instant) -> AccessEvent {
        TimerFired(timer)
    }
}

// ---- guards ------------------------------------------------------------------------

#[guard]
#[rule("R-TAR-2")]
fn has_unit_left(usage: &DailyUsage, day: MoscowDate) -> bool {
    usage.used_on(day) < DAILY_LIMIT
}

#[guard]
#[rule("R-TAR-5")]
fn still_counted(usage: &DailyUsage, message: MessageId) -> bool {
    usage.holds(message)
}

// ---- decisions and applications ----------------------------------------------------

impl Lifecycle for Access {
    #[rule("R-TAR-1", "R-CHAT-4", "R-SUB-2")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            // R-TAR-1: the trial starts at confirmation, not when the notice is processed.
            EmailConfirmed(confirmation) => {
                let ends_at = trial_end(confirmation.at());
                record(TrialStarted { ends_at }).schedule(TrialEnd, ends_at)
            }
            // R-TAR-1, R-CHAT-4: no access before email confirmation.
            UnitRequested(request) => no_change().emit(DenyUnit(Denial::email_not_confirmed(request))),
            UnitReleased(_) => ignore(),
            // R-SUB-2: a checkout needs a confirmed email, so a subscription comes first
            // only when its notice overtook the confirmation in the queue. The user is
            // confirmed: access starts subscribed, without a trial.
            SubscriptionStarted(_) => record(SubscriptionBegan),
            SubscriptionEnded(_) => ignore(),
            TimerFired(_) => ignore(),
        }
    }

    #[rule("R-TAR-1", "R-TAR-2", "R-TAR-3", "R-TAR-5", "R-TAR-7", "R-SUB-2", "R-SUB-4", "R-TAR-8")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (Trial { .. } | Free(_), EmailConfirmed(_)) => ignore(),
            // R-SUB-2: a confirmation that arrives after the subscription starts no trial.
            (Subscribed, EmailConfirmed(_)) => ignore(),

            // R-TAR-1, R-TAR-3, R-SUB-1: unlimited regimes grant every unit without counting it.
            (Trial { .. } | Subscribed, UnitRequested(request)) => no_change().emit(GrantUnit(Grant::new(request))),
            // R-TAR-2, R-TAR-6: a free unit counts on the Moscow day the message was sent.
            (Free(usage), UnitRequested(request)) if has_unit_left(usage, request.sent_on()) => {
                let usage = usage.reserve(request.sent_on(), request.message());
                record(UnitReserved(usage)).emit(GrantUnit(Grant::new(request)))
            }
            // R-TAR-7: the limit is used up until the end of that day.
            (Free(_), UnitRequested(request)) => no_change().emit(DenyUnit(Denial::limit_reached(request))),

            // R-TAR-5: a returned unit counts again only while it is still counted.
            (Free(usage), UnitReleased(release)) if still_counted(usage, release.message()) => {
                record(UnitReturned(usage.without(release.message())))
            }
            (Trial { .. } | Subscribed | Free(_), UnitReleased(_)) => ignore(),

            // R-SUB-4: subscribing during the trial ends the trial.
            (Trial { .. }, SubscriptionStarted(_)) => record(SubscriptionBegan).cancel(TrialEnd),
            (Free(_), SubscriptionStarted(_)) => record(SubscriptionBegan),
            (Subscribed, SubscriptionStarted(_)) => ignore(),

            // R-TAR-8: after a subscription ends the free counter starts empty: neither
            // messages sent under the subscription nor free units used before it count.
            (Subscribed, SubscriptionEnded(_)) => record(SubscriptionLapsed),
            (Trial { .. } | Free(_), SubscriptionEnded(_)) => ignore(),

            // R-TAR-1: after 72 hours the user moves to the free regime.
            (Trial { .. }, TimerFired(TrialEnd)) => record(TrialEnded),
            (Subscribed | Free(_), TimerFired(TrialEnd)) => ignore(),
        }
    }

    fn created(change: AccessChange) -> Result<Self, InconsistentLog> {
        match change {
            TrialStarted { ends_at } => Ok(Access(Trial { ends_at })),
            SubscriptionBegan => Ok(Access(Subscribed)),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: AccessChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            // R-TAR-3: the free counter starts empty, trial messages are not in it.
            (Trial { .. }, TrialEnded) => Free(DailyUsage::empty()),
            (Trial { .. } | Free(_), SubscriptionBegan) => Subscribed,
            (Subscribed, SubscriptionLapsed) => Free(DailyUsage::empty()),
            (Free(_), UnitReserved(usage)) => Free(usage),
            (Free(_), UnitReturned(usage)) => Free(usage),
            _ => return Err(InconsistentLog),
        };
        Ok(Access(next))
    }
}

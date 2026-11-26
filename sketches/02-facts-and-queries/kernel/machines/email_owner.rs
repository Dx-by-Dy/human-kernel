//! Who owns an email address (R-ACC-2, R-ACC-9).
//!
//! A named entity: its name is the normalized address. Every registration with an
//! address is a step of this one entity, and the driver runs its steps one at a time,
//! so two registrations at once cannot both take the address (D26). A query "is there
//! an account with this email" would not do: both registrations would read "no".
//!
//! ```text
//!   (absent) --Claim--> Taken --Release--> Free --Claim--> Taken
//!                       Taken --Claim--> rejected: email_taken
//! ```

use hk::{Decision, Dispatch, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Named, Never, Outgoing, guard};
use hk::{ignore, record, reject, rule};
use serde::{Deserialize, Serialize};

use crate::data::account::{Email, EmailReleased, Registration};
use crate::data::keys::{EmailAddress, User};
use crate::machines::account::{Account, AccountEvent};

#[derive(Serialize, Deserialize)]
pub struct EmailOwner(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    /// The address belongs to this account.
    Taken(Key<User>),
    /// The account was deleted; the address can be registered again (R-ACC-9).
    Free,
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum EmailOwnerEvent {
    /// Registration with this address. The shell sends it directly.
    Claim(Registration),
    /// The owner's account was deleted. Routed from the account machine.
    Release(EmailReleased),
}
use EmailOwnerEvent::*;

pub enum EmailOwnerChange {
    Claimed(Key<User>),
    Released,
}
use EmailOwnerChange::*;

pub enum EmailOwnerCommand {
    OpenAccount(Registration),
}
use EmailOwnerCommand::*;

pub enum EmailOwnerRejection {
    EmailTaken,
}
use EmailOwnerRejection::*;

impl EmailOwnerRejection {
    pub fn code(&self) -> &'static str {
        match self {
            EmailTaken => "email_taken",
        }
    }
}

impl Machine for EmailOwner {
    type Key = Key<EmailAddress>;
    type Event = EmailOwnerEvent;
    type Change = EmailOwnerChange;
    type Command = EmailOwnerCommand;
    type Timer = Never;
    type Rejection = EmailOwnerRejection;

    fn fired(timer: Never, _due: Instant) -> EmailOwnerEvent {
        match timer {}
    }
}

impl Named for EmailOwner {
    type Name = Email;
}

#[guard]
#[rule("R-ACC-9")]
fn released_by_owner(owner: Key<User>, release: &EmailReleased) -> bool {
    release.owner() == owner
}

impl Lifecycle for EmailOwner {
    #[rule("R-ACC-2")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            // The first registration with an address takes it.
            Claim(registration) => {
                record(Claimed(registration.user())).because("R-ACC-2").emit(OpenAccount(registration))
            }
            Release(_) => ignore(),
        }
    }

    #[rule("R-ACC-2", "R-ACC-9")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // Two accounts cannot have the same normalized email.
            (Taken(_), Claim(_)) => reject(EmailTaken).because("R-ACC-2"),
            // The email of a deleted account can be registered again.
            (Free, Claim(registration)) => {
                record(Claimed(registration.user())).because("R-ACC-9").emit(OpenAccount(registration))
            }
            (Taken(owner), Release(release)) if released_by_owner(*owner, &release) => record(Released),
            // A release from an earlier owner comes after the address was taken again.
            (Taken(_) | Free, Release(_)) => ignore(),
        }
    }

    fn created(change: EmailOwnerChange) -> Result<Self, InconsistentLog> {
        match change {
            Claimed(owner) => Ok(EmailOwner(Taken(owner))),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: EmailOwnerChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Free, Claimed(owner)) => Taken(owner),
            (Taken(_), Released) => Free,
            _ => return Err(InconsistentLog),
        };
        Ok(EmailOwner(next))
    }
}

impl Dispatch for EmailOwner {
    fn dispatch(command: EmailOwnerCommand) -> Outgoing {
        match command {
            // The new account is created under the key the driver issued for it.
            OpenAccount(registration) => {
                Outgoing::route::<Account>(registration.user(), AccountEvent::Open(registration))
            }
        }
    }
}

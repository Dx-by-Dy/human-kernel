//! The account machine, only what this sketch needs: opening an account and deleting
//! it (R-ACC-1, R-ACC-9). Confirmation, login and password reset are not here.
//!
//! ```text
//!   (absent) --Open--> Active --Delete--> Deleted
//! ```
//!
//! Deleting needs a fact: the user's sessions, found by a query. See README, finding 4,
//! for why this fact can miss a session created at the same moment.

use hk::{Decision, Dispatch, InconsistentLog, Input, Key, Lifecycle, Machine, Needs, Never, Outgoing, guard};
use hk::{ignore, record, reject, rule};

use crate::data::account::{AccountDeleted, Consent, Email, EmailReleased, PasswordHash, Registration};
use crate::data::keys::{ChatSession, User};
use crate::machines::email_owner::{EmailOwner, EmailOwnerEvent};
use crate::machines::session::{Session, SessionEvent};
use crate::queries::sessions_of;

pub struct Account(pub(crate) State);

pub(crate) enum State {
    Active { email: Email, password: PasswordHash, consent: Consent },
    /// Nothing is kept: the address and the sessions are released (R-ACC-9).
    Deleted,
}
use State::*;

pub enum AccountEvent {
    /// Routed from the owner of the address, once it is taken for this account.
    Open(Registration),
    /// The user deletes their account.
    Delete { actor: Key<User> },
}
use AccountEvent::*;

pub enum AccountChange {
    Opened { email: Email, password: PasswordHash, consent: Consent },
    Removed,
}
use AccountChange::*;

pub enum AccountCommand {
    ReleaseEmail(Email, EmailReleased),
    DeleteSession(Key<ChatSession>, AccountDeleted),
}
use AccountCommand::*;

pub enum AccountRejection {
    NoSuchAccount,
    NotYourAccount,
}
use AccountRejection::*;

impl Machine for Account {
    type Key = Key<User>;
    type Event = AccountEvent;
    type Change = AccountChange;
    type Command = AccountCommand;
    type Timer = Never;
    type Rejection = AccountRejection;

    fn fired(timer: Never) -> AccountEvent {
        match timer {}
    }

    // R-ACC-9: deleting an account deletes its sessions, so the decision needs them.
    fn needs(user: &Key<User>, event: &AccountEvent) -> Needs {
        match event {
            Delete { .. } => Needs::query(sessions_of(*user)),
            Open(_) => Needs::nothing(),
        }
    }
}

#[guard]
#[rule("R-ACC-9")]
fn is_self(account: Key<User>, actor: Key<User>) -> bool {
    account == actor
}

impl Lifecycle for Account {
    #[rule("R-ACC-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Open(registration) => {
                let (email, password, consent) = registration.into_parts();
                record(Opened { email, password, consent })
            }
            Delete { .. } => reject(NoSuchAccount),
        }
    }

    #[rule("R-ACC-9")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // An account is opened once: its address was taken for this key only.
            (Active { .. } | Deleted, Open(_)) => ignore(),

            (Active { .. } | Deleted, Delete { actor }) if !is_self(input.key, actor) => reject(NotYourAccount),
            // R-ACC-9: profile and sessions are deleted, the email can be registered again.
            (Active { email, .. }, Delete { .. }) => {
                let sessions = input.facts.get(&sessions_of(input.key));
                record(Removed)
                    .emit(ReleaseEmail(email.clone(), EmailReleased::new(input.key)))
                    .emit_each(sessions.iter().map(|(session, _)| DeleteSession(session, AccountDeleted::new(input.key))))
            }
            (Deleted, Delete { .. }) => reject(NoSuchAccount),
        }
    }

    fn created(change: AccountChange) -> Result<Self, InconsistentLog> {
        match change {
            Opened { email, password, consent } => Ok(Account(Active { email, password, consent })),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: AccountChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Active { .. }, Removed) => Deleted,
            _ => return Err(InconsistentLog),
        };
        Ok(Account(next))
    }
}

impl Dispatch for Account {
    fn dispatch(command: AccountCommand) -> Outgoing {
        match command {
            // The address is a name: its owner entity is found by the address itself.
            ReleaseEmail(email, release) => {
                Outgoing::route_named::<EmailOwner>(email, EmailOwnerEvent::Release(release))
            }
            DeleteSession(session, deleted) => Outgoing::route::<Session>(session, SessionEvent::Purge(deleted)),
        }
    }
}

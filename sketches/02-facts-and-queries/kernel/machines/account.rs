//! The account machine, only what this sketch needs: opening an account, opening
//! sessions and deleting the account (R-ACC-1, R-CHAT-1, R-ACC-9). Confirmation, login
//! and password reset are not here.
//!
//! ```text
//!   (absent) --Open--> Active --CreateSession--> Active (one more session key)
//!                      Active --Delete--> Deleted --CreateSession--> rejected
//! ```
//!
//! The account is a resource entity for its sessions (D52): a session is created only
//! through it, and it keeps their keys. The driver runs its steps one at a time, so a
//! session is either created before the deletion, and then purged with the others, or
//! after it, and then refused. A query for the user's sessions could miss one created
//! at the same moment (README, finding 4).

use hk::{Decision, Dispatch, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, Outgoing, guard};
use hk::{ignore, record, reject, rule};
use serde::{Deserialize, Serialize};

use crate::data::account::{AccountDeleted, Consent, Email, EmailReleased, PasswordHash, Registration};
use crate::data::account::{SessionKeys, SessionOpened};
use crate::data::chat::Sphere;
use crate::data::keys::{ChatSession, User};
use crate::machines::email_owner::{EmailOwner, EmailOwnerEvent};
use crate::machines::session::{Session, SessionEvent};

#[derive(Serialize, Deserialize)]
pub struct Account(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    Active {
        email: Email,
        password: PasswordHash,
        consent: Consent,
        sessions: SessionKeys,
    },
    /// Nothing is kept: the address and the sessions are released (R-ACC-9).
    Deleted,
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum AccountEvent {
    /// Routed from the owner of the address, once it is taken for this account.
    Open(Registration),
    /// The user opens a session in a sphere. The driver issued `session` (D44); the
    /// shell puts it here and returns it to the client.
    CreateSession { actor: Key<User>, session: Key<ChatSession>, sphere: Sphere },
    /// The user deletes their account.
    Delete { actor: Key<User> },
}
use AccountEvent::*;

pub enum AccountChange {
    Opened { email: Email, password: PasswordHash, consent: Consent },
    SessionAdded(Key<ChatSession>),
    Removed,
}
use AccountChange::*;

pub enum AccountCommand {
    OpenSession(Key<ChatSession>, SessionOpened),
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

    fn fired(timer: Never, _due: Instant) -> AccountEvent {
        match timer {}
    }
}

#[guard]
#[rule("R-CHAT-1", "R-ACC-9")]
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
            CreateSession { .. } | Delete { .. } => reject(NoSuchAccount),
        }
    }

    #[rule("R-CHAT-1", "R-ACC-9")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // An account is opened once: its address was taken for this key only.
            (Active { .. } | Deleted, Open(_)) => ignore(),

            // A session belongs to the user who opens it, in the sphere chosen now.
            (Active { .. } | Deleted, CreateSession { actor, .. }) if !is_self(input.key, actor) => {
                reject(NotYourAccount).because("R-CHAT-1")
            }
            (Active { .. }, CreateSession { session, sphere, .. }) => record(SessionAdded(session))
                .emit(OpenSession(session, SessionOpened::new(input.key, sphere, input.now))),
            // A deleted account opens no sessions.
            (Deleted, CreateSession { .. }) => reject(NoSuchAccount).because("R-ACC-9"),

            (Active { .. } | Deleted, Delete { actor }) if !is_self(input.key, actor) => reject(NotYourAccount),
            // Profile and sessions are deleted, the email can be registered again.
            (Active { email, sessions, .. }, Delete { .. }) => record(Removed)
                .because("R-ACC-9")
                .emit(ReleaseEmail(email.clone(), EmailReleased::new(input.key)))
                .emit_each(sessions.iter().map(|session| DeleteSession(session, AccountDeleted::new(input.key)))),
            (Deleted, Delete { .. }) => reject(NoSuchAccount),
        }
    }

    fn created(change: AccountChange) -> Result<Self, InconsistentLog> {
        match change {
            Opened { email, password, consent } => {
                Ok(Account(Active { email, password, consent, sessions: SessionKeys::none() }))
            }
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: AccountChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Active { email, password, consent, sessions }, SessionAdded(session)) => {
                Active { email, password, consent, sessions: sessions.with(session) }
            }
            (Active { .. }, Removed) => Deleted,
            _ => return Err(InconsistentLog),
        };
        Ok(Account(next))
    }
}

impl Dispatch for Account {
    fn dispatch(command: AccountCommand) -> Outgoing {
        match command {
            OpenSession(session, opened) => Outgoing::route::<Session>(session, SessionEvent::Create(opened)),
            // The address is a name: its owner entity is found by the address itself.
            ReleaseEmail(email, release) => {
                Outgoing::route_named::<EmailOwner>(email, EmailOwnerEvent::Release(release))
            }
            DeleteSession(session, deleted) => Outgoing::route::<Session>(session, SessionEvent::Purge(deleted)),
        }
    }
}

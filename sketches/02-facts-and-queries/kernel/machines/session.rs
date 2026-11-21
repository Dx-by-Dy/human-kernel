//! The session machine of step 1, only what changes in this sketch: creation through
//! the account (D52), deleting a session (R-CHAT-3, R-ACC-9) and its row for queries
//! (R-CHAT-2). Everything not shown is as in
//! `sketches/01-access-and-messages/kernel/machines/session.rs`.

use hk::{Instant, Key, guard, ignore, no_change, record, reject, rule};
use hk_query::{Column, Indexed};

use crate::data::account::{AccountDeleted, SessionOpened};
use crate::data::chat::Sphere;
use crate::data::keys::User;

pub(crate) enum State {
    Open(Chat),
    Reserving(Chat, Pending),
    Assessing(Chat, Accepted),
    Answering(Chat, Accepted),
    /// New. Messages and feed are gone (R-CHAT-3); only the owner is kept, so that a
    /// later request from someone else still gets `not_your_session`.
    Deleted { owner: Key<User> },
}

pub enum SessionEvent {
    /// Changed: routed from the account machine, which keeps the key of every session it
    /// opens (D52). The shell can no longer create a session directly.
    Create(SessionOpened),
    // ... SendMessage, UnitGranted, UnitDenied, RiskAssessed, CoachReplied, CoachFailed,
    // TimerFired as in step 1
    /// New. The user deletes their session (R-CHAT-3).
    Delete { actor: Key<User> },
    /// New. The owner's account was deleted. Routed from the account machine; never
    /// refused (R-ACC-9).
    Purge(AccountDeleted),
}

pub enum SessionChange {
    /// Changed: carries the creation instant, for the session list (R-CHAT-2). It is the
    /// business time from `SessionOpened`, not the step time: the event is routed (D43).
    /// `Chat` keeps it and gets `created_at()`.
    Created { owner: Key<User>, sphere: Sphere, at: Instant },
    // ... as in step 1
    SessionDeleted,
}

#[guard]
#[rule("R-ACC-9")]
fn purged_by_owner(state: &State, deleted: &AccountDeleted) -> bool {
    state.owner() == deleted.owner()
}

// In decide_new, the changed arm and two new ones:
//
//     // R-CHAT-1: the account opened this session for its owner.
//     Create(opened) => record(Created { owner: opened.owner(), sphere: opened.sphere(), at: opened.at() }),
//     Delete { .. } => reject(NoSuchSession),
//     // The account deleted before this session was created: nothing to purge yet. The
//     // account routed `Create` before `Purge`, so this happens only if routes overtake
//     // each other (README, finding 12).
//     Purge(_) => ignore(),
//
// In decide, the changed arm. Step 1 refused a repeated `Create` with `already_exists`;
// now it is routed, and a refused routed event is a kernel error (D45, item 4):
//
//     (Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. }, Create(_)) => ignore(),
//
// The new arms. Every arm of step 1 that lists all states gets `| Deleted { .. }`:
// the compiler points at each of them (step 1, finding 6). In `Deleted` new messages
// are refused with `no_such_session`, late answers and timers are ignored, and a late
// unit goes back as in `Open`.
//
//     // R-CHAT-3: only the owner deletes a session, in any state.
//     (state, Delete { actor }) if !owned_by(state, &actor) => reject(NotYourSession),
//     // R-CHAT-3, R-TAR-5: a message in flight gives its unit back; its late answers are ignored.
//     (Open(_) | Reserving(..), Delete { .. }) => record(SessionDeleted),
//     (Assessing(_, accepted) | Answering(_, accepted), Delete { .. }) => record(SessionDeleted)
//         .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
//         .cancel(AnswerDeadline(accepted.id())),
//     (Deleted { .. }, Delete { .. }) => reject(NoSuchSession),
//
//     // R-ACC-9: the same, when the account goes. Another account may hold this key if
//     // the shell reused it (README, finding 14), so the owner is checked.
//     (state, Purge(deleted)) if !purged_by_owner(state, &deleted) => ignore(),
//     (Open(_) | Reserving(..), Purge(_)) => record(SessionDeleted),
//     (Assessing(_, accepted) | Answering(_, accepted), Purge(_)) => record(SessionDeleted)
//         .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
//         .cancel(AnswerDeadline(accepted.id())),
//     (Deleted { .. }, Purge(_)) => ignore(),
//
// In evolve, one new arm:
//
//     (state, SessionDeleted) => Deleted { owner: state.owner() },

// ---- the row for queries (new) -----------------------------------------------------

/// What queries see of a session: whose it is, when it was created and its sphere.
/// Nothing from the feed: no query in the kernel needs it.
pub struct SessionRow {
    owner: Key<User>,
    created_at: Instant,
    sphere: Sphere,
}

impl SessionRow {
    pub(crate) fn created_at(&self) -> Instant {
        self.created_at
    }

    pub(crate) fn sphere(&self) -> Sphere {
        self.sphere
    }
}

impl Indexed for Session {
    type Row = SessionRow;

    // R-CHAT-3, R-ACC-9: a deleted session is in no list and no count.
    fn row(&self) -> Option<SessionRow> {
        match &self.0 {
            Open(chat) | Reserving(chat, _) | Assessing(chat, _) | Answering(chat, _) => {
                Some(SessionRow { owner: chat.owner(), created_at: chat.created_at(), sphere: chat.sphere() })
            }
            Deleted { .. } => None,
        }
    }
}

pub const OWNER: Column<SessionRow, Key<User>> = Column::new("owner", |row| row.owner);

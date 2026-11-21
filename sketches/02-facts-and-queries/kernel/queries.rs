//! Queries of the kernel (D16, D48). Each one is data: a human reads it as the
//! definition of what the kernel asks for, the reference in memory gives its meaning,
//! and the driver runs it by an indexed column. An answer goes to a contract or, declared
//! in `needs`, to a decision as a fact (D56).

use hk::{Key, rule};
use hk_query::Query;

use crate::data::keys::User;
use crate::machines::profile::{PROFILE_OWNER, Profile};
use crate::machines::session::{OWNER, Session};

/// The sessions of a user, for the session list (R-CHAT-2). Deleting the account does
/// not use it: the account keeps the keys of its sessions (D52).
#[rule("R-CHAT-2")]
pub fn sessions_of(user: Key<User>) -> Query<Session> {
    Query::by(OWNER, user)
}

/// The profile of a user, for the coach prompt (R-CHAT-7): one row, or none if the user
/// skipped every onboarding step (R-PRF-2). A fact of the session (D56).
#[rule("R-CHAT-7")]
pub fn profile_of(user: Key<User>) -> Query<Profile> {
    Query::by(PROFILE_OWNER, user)
}

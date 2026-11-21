//! Queries of the kernel (D16, D48). Each one is data: a human reads it as the
//! definition of what the kernel asks for, the reference in memory gives its meaning,
//! and the driver runs it by an indexed column. Answers go to contracts only: decisions
//! get no facts (D53).

use hk::{Key, rule};
use hk_query::Query;

use crate::data::keys::User;
use crate::machines::session::{OWNER, Session};

/// The sessions of a user, for the session list (R-CHAT-2). Deleting the account does
/// not use it: the account keeps the keys of its sessions (D52).
#[rule("R-CHAT-2")]
pub fn sessions_of(user: Key<User>) -> Query<Session> {
    Query::by(OWNER, user)
}

//! Queries of the kernel (D16). Each one is data: a human reads it as the definition of
//! what the kernel asks for, the reference interpreter gives its meaning, and the driver
//! generates SQL from it.

use hk::{Key, rule};
use hk_query::Query;

use crate::data::keys::User;
use crate::machines::session::{OWNER, Session};

/// The sessions of a user: for the session list (R-CHAT-2) and for deleting the
/// account (R-ACC-9). A query is a lookup by one column (D48).
#[rule("R-CHAT-2", "R-ACC-9")]
pub fn sessions_of(user: Key<User>) -> Query<Session> {
    Query::by(OWNER, user)
}

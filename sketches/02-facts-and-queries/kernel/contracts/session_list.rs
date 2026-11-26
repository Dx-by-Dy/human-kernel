//! The session list (R-CHAT-2): the user's sessions grouped by the Moscow calendar date
//! of creation, newest first.
//!
//! A contract over a query answer, not over one state. `Rows` is built only by the
//! query executor, so the shell can choose which user's list to ask for, as it chooses
//! the actor of an event, but cannot hand in rows of its own (README, finding 5).

use alloc::string::String;
use alloc::vec::Vec;
use hk::{Contract, Instant, Key, rule};
use hk_query::Rows;
use serde::Serialize;

use crate::data::keys::ChatSession;
use crate::data::time::MoscowDate;
use crate::machines::session::{Session, SessionRow};

/// A snapshot for the client.
#[derive(Serialize)]
pub struct SessionList {
    pub groups: Vec<DayGroup>,
}
impl Contract for SessionList {}

#[derive(Serialize)]
pub struct DayGroup {
    /// "today", "yesterday" or the date as "2026-11-20".
    pub label: String,
    pub sessions: Vec<ListedSession>,
}

#[derive(Serialize)]
pub struct ListedSession {
    pub session: Key<ChatSession>,
    /// "business", "career", "life" or "general" (R-COM-4).
    pub sphere: &'static str,
}

#[rule("R-CHAT-2")]
pub fn session_list(sessions: &Rows<Session>, now: Instant) -> SessionList {
    let mut newest_first: Vec<(Key<ChatSession>, &SessionRow)> = sessions.iter().collect();
    // Sessions created in the same second keep the key order, so the list does not
    // depend on how storage returns them.
    newest_first.sort_by(|(a_key, a), (b_key, b)| b.created_at().cmp(&a.created_at()).then(a_key.cmp(b_key)));

    let today = MoscowDate::of(now);
    let mut groups: Vec<(MoscowDate, DayGroup)> = Vec::new();
    for (session, row) in newest_first {
        let day = MoscowDate::of(row.created_at());
        let listed = ListedSession { session, sphere: row.sphere().name() };
        match groups.last_mut() {
            Some((group_day, group)) if group_day.is(day) => group.sessions.push(listed),
            Some(_) | None => groups.push((day, DayGroup { label: label(day, today), sessions: alloc::vec![listed] })),
        }
    }
    SessionList { groups: groups.into_iter().map(|(_, group)| group).collect() }
}

#[rule("R-CHAT-2")]
fn label(day: MoscowDate, today: MoscowDate) -> String {
    match (day.is(today), day.is(today.previous())) {
        (true, _) => String::from("today"),
        (false, true) => String::from("yesterday"),
        // `iso` is a civil-date calculation in `data/time.rs`, not shown in the sketch.
        (false, false) => day.iso(),
    }
}

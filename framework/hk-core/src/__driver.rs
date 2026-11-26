//! For the driver only (D42, D44, D58). The shell never calls these; `hk-check` reports
//! a call from outside the framework.
//!
//! The driver is another crate, so what it needs from inside this one is public here:
//! the step itself, what a step leaves behind, facts answered from stored rows, and
//! identifiers to and from their stored form. Rust cannot let only one crate call a
//! public function, so these are public, hidden from the docs, and guarded by the check.

use crate::facts::{Facts, Lookup, LookupFailed, Needs};
use crate::ids::{EntityKey, EventUid, Id, Key};

pub use crate::decision::Decided;
pub use crate::dispatch::{Leaving, Route, To};
pub use crate::facts::{ColumnValue, RowSource, StoredRows};
pub use crate::step::{StepError, Stepped, TimerOp, step};

pub fn key_from_raw<T>(raw: u128) -> Key<T> {
    Key::from_raw(raw)
}

pub fn key_to_raw<T>(key: Key<T>) -> u128 {
    key.raw()
}

pub fn entity_key_from_raw<K: EntityKey>(raw: u128) -> K {
    K::from_raw(raw)
}

pub fn entity_key_to_raw<K: EntityKey>(key: K) -> u128 {
    key.to_raw()
}

pub fn id_from_raw<T>(raw: u128) -> Id<T> {
    Id::from_raw(raw)
}

pub fn id_to_raw<T>(id: Id<T>) -> u128 {
    id.raw()
}

pub fn event_uid_from_raw(raw: u128) -> EventUid {
    EventUid::from_raw(raw)
}

pub fn event_uid_to_raw(uid: EventUid) -> u128 {
    uid.raw()
}

/// Stored rows for `FactQuery::answer_from`.
pub fn lookup(source: &mut dyn RowSource) -> Lookup<'_> {
    Lookup::new(source)
}

/// The facts of a step, answered from stored rows.
pub fn facts_from(needs: Needs, lookup: &mut Lookup<'_>) -> Result<Facts, LookupFailed> {
    needs.answer_from(lookup)
}

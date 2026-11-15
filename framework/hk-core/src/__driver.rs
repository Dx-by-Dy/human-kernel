//! For the driver only (D42, D44). The shell never calls these; `hk-check` reports a
//! call from outside the framework.
//!
//! Identifiers and witnesses are stored, so something has to rebuild them from their
//! stored form. Rust cannot let only one crate call a public function, so these are
//! public, hidden from the docs, and guarded by the check.

use crate::ids::{EventUid, Id, Key};

pub fn key_from_raw<T>(raw: u128) -> Key<T> {
    Key::from_raw(raw)
}

pub fn key_to_raw<T>(key: Key<T>) -> u128 {
    key.raw()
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

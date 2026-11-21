//! Kernel side of human-kernel.
//!
//! A kernel crate depends on this one and nothing else from the framework. It gives:
//!
//! - type classes of kernel types: [`Value`], [`Witness`], [`Obligation`], [`Identity`];
//! - identifiers issued by the driver: [`Key`], [`Id`], [`EventUid`], and [`EntityKey`],
//!   what the key of an entity is;
//! - time as an input: [`Instant`], [`Duration`];
//! - machines: [`Machine`], [`Input`], [`Lifecycle`], named entities [`Named`] and the
//!   empty type [`Never`];
//! - facts: [`Needs`] and [`Facts`], with [`FactQuery`] and [`Memory`] for `hk-query`;
//! - decisions: [`record`], [`no_change`], [`ignore`], [`reject`] and [`Decision`];
//! - where commands go: [`Dispatch`], [`Outgoing`], [`Payload`];
//! - marker attributes [`rule`] and [`guard`], which generate nothing;
//! - behind the `testing` feature, the simulator [`testing::Sim`].
//!
//! Terms are those of `ARCHITECTURE.md`, decisions are referenced as (Dn).

#![no_std]
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic
)]
// Until `hk-driver` exists (step 4 of D37), only the simulator reads decisions, routes
// and payloads, so without it they look unused.
#![cfg_attr(not(feature = "testing"), allow(dead_code))]

extern crate alloc;

mod class;
mod decision;
mod dispatch;
mod facts;
mod ids;
mod machine;
mod time;

#[cfg(feature = "testing")]
pub mod testing;

#[doc(hidden)]
pub mod __driver;

pub use class::{Identity, Obligation, Value, Witness};
pub use decision::{Decision, MalformedDecision, ignore, no_change, record, reject};
pub use dispatch::{Dispatch, Outgoing, Payload};
pub use facts::{FactQuery, Facts, Memory, Needs};
pub use hk_macros::{guard, rule};
pub use ids::{EntityKey, EventUid, Id, Key};
pub use machine::{InconsistentLog, Input, Lifecycle, Machine, Named, Never};
pub use time::{Duration, Instant};

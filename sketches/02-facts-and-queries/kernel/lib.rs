//! Kernel sketch for step 3: the kernel of step 1 (tariff regimes, the daily limit,
//! accepting a message) plus accounts, the owner of an email address, payment records,
//! deleting sessions and accounts, and the session list. Written in step 3 against an
//! imagined API, then compiled against `hk-core` and `hk-query`.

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

extern crate alloc;

pub mod calc;
pub mod contracts;
pub mod data;
pub mod machines;
pub mod queries;

#[cfg(test)]
mod scenarios;

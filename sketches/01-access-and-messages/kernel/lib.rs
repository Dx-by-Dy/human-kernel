//! Kernel sketch for step 1: tariff regimes, the daily limit and accepting a message.
//! Written against the imagined API in `../api.rs`; it is not compiled yet.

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

#[cfg(test)]
mod scenarios;

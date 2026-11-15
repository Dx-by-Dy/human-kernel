//! Kernel sketch for step 1: tariff regimes, the daily limit and accepting a message.
//! Written in step 1 against an imagined API; compiled against `hk-core` since step 2.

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

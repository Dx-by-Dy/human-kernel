//! The kernel of a shop with orders and stock: the example of human-kernel. Every
//! business rule of `REQUIREMENTS.md` is here; the shell only moves data.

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

pub mod data;
pub mod order;
pub mod stock;
pub mod view;

#[cfg(test)]
mod scenarios;

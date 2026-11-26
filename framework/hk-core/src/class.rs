//! Type classes of kernel types (D29, D38, D41).
//!
//! Every domain type of a kernel implements exactly one of `Value`, `Witness` or
//! `Identity`; a contract implements `Contract`. The traits have no methods: they let
//! the driver put bounds on types, and they let `hk-check` find the class of a type.

use core::hash::Hash;

/// A plain domain value (`Money`, `Email`). `Clone` and `Copy` are allowed.
pub trait Value {}

/// A domain type that only one kernel function creates, so having one proves where
/// it came from. No `Clone`, no `Copy`, so it is used at most once. It may be dropped.
pub trait Witness {}

/// A witness that must not be lost: it has to be kept or handed on. `hk-check`
/// forbids binding it to `_` and dropping it.
///
/// The compiler tracks an obligation while it is inside an event or a command. Once
/// a state keeps it, `decide(&self)` only sees a reference, so the state holds it as a
/// value and a scenario invariant checks that it is not lost (`Sim::invariant`).
pub trait Obligation: Witness {}

/// An identifier with no business meaning. Comparison and hashing are allowed
/// because there is nothing to observe in it.
pub trait Identity: Copy + Eq + Ord + Hash {}

/// A contract: a transparent snapshot the kernel gives outside, for showing and for
/// what can be done now (D20). Its fields are public by design; the machine still has
/// the final word. Types reachable through its public fields are part of it (D61).
pub trait Contract {}

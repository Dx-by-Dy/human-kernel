//! Driver of human-kernel: runs the steps of kernel machines over SQLite (D23, D58).
//!
//! The shell builds one [`Driver`] per database: it registers every machine, every
//! collection and one executor per kind of command, then starts it. After that:
//!
//! - [`Driver::send`] runs one step for an event and returns [`Sent`];
//! - [`Driver::state`] and [`Driver::answer`] read what contracts need;
//! - [`Driver::run_steps`] fires timers and delivers routed events, and
//!   [`Driver::run_commands`] hands commands to executors. The shell calls them from its
//!   own threads; tests call [`Driver::run_until_idle`].
//!
//! What the driver guarantees:
//!
//! - a step is one SQLite transaction: the new state, its row, the step input in the
//!   input log, the routed events and commands in the outbox and the timers are stored
//!   together or not at all, and steps run one at a time (D58, item 3);
//! - an event whose UID was already processed is dropped (D31);
//! - a kernel error (a malformed decision, an inconsistent log, a panic, a rejection of
//!   an event nobody waits for) commits nothing (D45, D51);
//! - routes from one entity to another arrive in the order of the steps that produced
//!   them (D54), and a receiver's timers due by the time a routed event was produced
//!   fire before it (D43);
//! - a command reaches its executor at least once, and the executor's reply is a step
//!   committed together with closing the command (D58, item 10);
//! - facts and contract answers come from stored rows, built by the framework (D16, D49).
//!
//! With [`Builder::trace`] each step also writes the "why" trace (D65), read with
//! [`Driver::trace_of`].
//!
//! Kernel data is stored as JSON through serde (D58, item 1); names of named entities
//! as their `postcard` bytes (D51, D57).

#![forbid(unsafe_code)]

mod clock;
mod driver;
mod error;
mod ids;
mod registry;
mod schema;
mod step;
mod work;

pub use clock::{Clock, ManualClock, SystemClock};
pub use driver::{Builder, Delivery, Driver, Progress, Reply, Retry, Sent, Stuck, Why};
pub use error::{DriverError, KernelError};
pub use hk_core::__driver::Decided;

use hk_core::{Dispatch, Lifecycle, Machine};

/// What the driver stores of a kernel type: its serde form (D58, item 1). Kernel types
/// derive `Serialize` and `Deserialize`; a value with an invariant deserializes through
/// its decoder, so stored data passes the same checks as untrusted input (D15).
pub trait Stored: serde::Serialize + serde::de::DeserializeOwned + 'static {}
impl<T: serde::Serialize + serde::de::DeserializeOwned + 'static> Stored for T {}

/// A machine the driver can run: its state, events and timers are stored.
pub trait StoredMachine: Machine<Event: Stored, Timer: Stored> + Lifecycle + Dispatch + Stored {}
impl<M: Machine<Event: Stored, Timer: Stored> + Lifecycle + Dispatch + Stored> StoredMachine for M {}

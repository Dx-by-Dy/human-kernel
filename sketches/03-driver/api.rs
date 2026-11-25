//! Paper sketch of `hk-driver` (step 4 of D37). Not compiled: an imagined API to judge
//! before writing the implementation. Numbers in brackets, like [F3], are findings in
//! `README.md`.
//!
//! Three parts:
//! 1. `hk-driver`: what the shell sees.
//! 2. Changes to `hk-core` and `hk-query` that the driver needs.
//! 3. The SQLite schema.

// =====================================================================================
// 1. hk-driver: the public API
// =====================================================================================

use std::path::Path;

use hk::{Dispatch, Duration, EventUid, FactQuery, Id, Instant, Key, Lifecycle, Named, Payload};
use hk_query::Indexed;

/// What the driver stores of a kernel type: its serde form [F1]. Kernel types derive
/// `Serialize` and `Deserialize`; a value with an invariant deserializes through its
/// decoder (`#[serde(try_from = "...")]`), so stored data passes the same checks as
/// untrusted input (D15).
pub trait Stored: serde::Serialize + serde::de::DeserializeOwned + 'static {}
impl<T: serde::Serialize + serde::de::DeserializeOwned + 'static> Stored for T {}

/// The driver: steps, the outbox, timers, queries. One per database. `Send + Sync`;
/// every call is blocking [F9].
pub struct Driver {/* path, registry, clock, connections */}

/// What the driver must know before it starts. Built in the shell: this is wiring.
pub struct Builder {/* registry under construction */}

impl Driver {
    /// Opens or creates the database. The schema is the framework's own: no table per
    /// machine [F8].
    pub fn open(path: impl AsRef<Path>, clock: impl Clock) -> Builder {
        todo!()
    }
}

impl Builder {
    /// A machine whose entities the driver stores. `name` is its name in the database:
    /// renaming it orphans the stored entities [F7].
    pub fn machine<M>(self, name: &'static str) -> Self
    where
        M: Lifecycle + Dispatch + Stored,
        M::Event: Stored,
        M::Timer: Stored,
    {
        todo!()
    }

    /// A named machine (D51). Names are stored as their `postcard` bytes (D57).
    pub fn named<M>(self, name: &'static str) -> Self
    where
        M: Named + Lifecycle + Dispatch + Stored,
        M::Event: Stored,
        M::Timer: Stored,
    {
        todo!()
    }

    /// A collection (D49): after each step the driver stores the row and the values of
    /// the columns the kernel lists in `Indexed::columns` [F5].
    pub fn indexed<M>(self) -> Self
    where
        M: Indexed,
        M::Row: Stored,
    {
        todo!()
    }

    /// The executor of one payload type: one executor per kind of command. It runs
    /// outside any transaction and must be idempotent. `Ok(reply)` closes the command:
    /// the driver runs the reply event as a step and removes the command from the outbox
    /// in one transaction. `Err(Retry)` is a transient failure; the driver runs the
    /// executor again later [F10].
    pub fn executor<P>(
        self,
        name: &'static str,
        run: impl Fn(Delivery<P>) -> Result<Reply, Retry> + Send + Sync + 'static,
    ) -> Self
    where
        P: Payload + Stored,
    {
        todo!()
    }

    /// Creates the schema, checks that every stored entity still decodes, and recomputes
    /// the rows and columns of every collection (question 57, [F5]). Fails if stored
    /// data no longer passes the kernel's decoders: that needs an explicit migration.
    pub fn start(self) -> Result<Driver, StartError> {
        todo!()
    }
}

impl Driver {
    // ---- identifiers (D44) ------------------------------------------------------------

    /// A key nobody has: 128 random bits [F6].
    pub fn new_key<T>(&self) -> Key<T> {
        todo!()
    }

    pub fn new_id<T>(&self) -> Id<T> {
        todo!()
    }

    /// A fresh UID, for an event nobody will send again.
    pub fn new_uid(&self) -> EventUid {
        todo!()
    }

    /// The UID of an event that may arrive again: a webhook by the provider's event ID,
    /// a request by the client's idempotency key. The same source and ID always give
    /// the same UID, so the second delivery is dropped (D31) [F6].
    pub fn uid_of(&self, source: &str, external_id: &str) -> EventUid {
        todo!()
    }

    pub fn now(&self) -> Instant {
        todo!()
    }

    // ---- steps --------------------------------------------------------------------------

    /// Runs one step for an event the shell sends directly and returns when it is
    /// committed. Routed events and commands it produces are in the outbox by then; the
    /// background work delivers them.
    pub fn send<M>(&self, uid: EventUid, to: M::Key, event: M::Event) -> Result<Sent<M>, DriverError>
    where
        M: Lifecycle + Dispatch + Stored,
    {
        todo!()
    }

    /// `send` for a named entity (D51).
    pub fn send_named<M>(&self, uid: EventUid, to: M::Name, event: M::Event) -> Result<Sent<M>, DriverError>
    where
        M: Named + Lifecycle + Dispatch + Stored,
    {
        todo!()
    }

    // ---- reading, for contracts ---------------------------------------------------------

    /// The committed state of one entity. The shell hands it to a contract function.
    pub fn state<M: Lifecycle + Stored>(&self, key: M::Key) -> Result<Option<M>, DriverError> {
        todo!()
    }

    pub fn state_named<M: Named + Lifecycle + Stored>(&self, name: &M::Name) -> Result<Option<M>, DriverError> {
        todo!()
    }

    /// The answer to a query from stored rows, as a contract gets it (D51, item 4). The
    /// same code answers the facts of a step.
    pub fn answer<Q: FactQuery>(&self, query: Q) -> Result<Q::Answer, DriverError> {
        todo!()
    }

    // ---- background work [F9] -----------------------------------------------------------

    /// Fires due timers and delivers routed events, each as a step of its own, until
    /// none are left. Before a routed event, the receiver's timers due at or before the
    /// step time that produced it fire first (D43). Routes from one entity to another
    /// go in the order of the steps that produced them (D54).
    pub fn run_steps(&self) -> Result<Progress, DriverError> {
        todo!()
    }

    /// Runs the commands waiting in the outbox through their executors, at least once.
    pub fn run_commands(&self) -> Result<Progress, DriverError> {
        todo!()
    }

    /// For tests: `run_steps` and `run_commands` until both have nothing to do.
    pub fn run_until_idle(&self) -> Result<(), DriverError> {
        todo!()
    }

    /// Outbox entries the driver stopped on because the kernel failed on them [F4].
    pub fn stuck(&self) -> Result<Vec<Stuck>, DriverError> {
        todo!()
    }
}

/// How a step ended for the sender.
pub enum Sent<M: hk::Machine> {
    /// Committed: a change, an ignore, or effects without a change.
    Done,
    /// Refused; nothing was stored except the input log entry.
    Rejected(M::Rejection),
    /// An event with this UID was already processed; nothing happened [F6].
    Duplicate,
}

/// One command handed to its executor.
pub struct Delivery<P> {
    payload: P,
    /// Which attempt this is, from 1. The executor decides when to give up and report a
    /// failure event: the budget is infrastructure, the failure is for the kernel (D22).
    attempt: u32,
}

impl<P> Delivery<P> {
    pub fn payload(&self) -> &P {
        &self.payload
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }
}

/// What an executor reports back: one event for one entity, or nothing. The driver
/// gives it a UID derived from the outbox entry, so a command executed twice is
/// reported once [F10]. Type-erased like a route.
pub struct Reply {/* machine, key or name, event */}

impl Reply {
    pub fn to<M: Lifecycle + Dispatch + Stored>(key: M::Key, event: M::Event) -> Self {
        todo!()
    }

    pub fn to_named<M: Named + Lifecycle + Dispatch + Stored>(name: M::Name, event: M::Event) -> Self {
        todo!()
    }

    /// The command needs no answer (an email was sent).
    pub fn nothing() -> Self {
        todo!()
    }
}

/// A transient failure: run the command again after `after`.
pub struct Retry {
    pub after: Duration,
}

pub enum DriverError {
    /// SQLite failed. Nothing was committed; the call may be repeated.
    Storage(rusqlite::Error),
    /// The kernel broke a rule of the framework. Nothing was committed [F3].
    Kernel(KernelError),
    /// Stored data no longer decodes. Needs a migration.
    Decode { machine: &'static str, error: String },
    /// A route or a payload of a type the builder does not know [F7].
    NotRegistered(&'static str),
}

pub enum KernelError {
    /// `ignore()` or `reject()` with effects, `no_change()` without effects.
    Malformed(hk::MalformedDecision),
    /// `evolve` or `created` refused the change.
    InconsistentLog,
    /// A routed event or a timer firing was rejected: it has no sender (D45, item 4).
    RejectedWithoutSender,
    /// The kernel panicked, such as asking for a fact `needs` did not declare (D51) [F3].
    Panicked(String),
}

/// An outbox entry the driver stopped on. Deliveries to the same entity wait behind it,
/// so that the order of D54 holds [F4].
pub struct Stuck {
    pub machine: &'static str,
    pub error: KernelError,
    pub since: Instant,
}

pub struct Progress {
    pub done: usize,
}

pub enum StartError {
    Storage(rusqlite::Error),
    Decode { machine: &'static str, error: String },
    /// Two machines or payloads registered under one name, or one type twice.
    Wiring(String),
}

/// Where step time comes from (D43). The kernel has no clock; the driver has this one.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> Instant;
}

/// The system clock, in whole seconds.
pub struct SystemClock;

/// A clock tests move by hand; clones share one time.
#[derive(Clone)]
pub struct ManualClock {/* Arc<Mutex<Instant>> */}

impl ManualClock {
    pub fn starting_at(now: Instant) -> Self {
        todo!()
    }

    pub fn advance_to(&self, at: Instant) {
        todo!()
    }
}

// =====================================================================================
// 2. Changes to hk-core and hk-query
// =====================================================================================

mod hk_core_changes {
    //! [F2] One step function for both the simulator and the driver. Today the simulator
    //! has its own `Sim::step`, and the driver cannot call `Decision::into_parts` or read
    //! `Outgoing`: they are `pub(crate)`. So the step itself moves to `hk-core`, and
    //! `__driver` exposes it. The simulator calls the same function, so the meaning of a
    //! step cannot differ between scenarios and production.

    /// In `hk::__driver`.
    pub fn step<M: Lifecycle + Dispatch>(current: Option<&M>, input: Input<M>) -> Result<Stepped<M>, StepError> {
        todo!()
    }

    /// What a step produced, before anything is stored.
    pub struct Stepped<M: Machine> {
        /// The new state, or `None` if the entity did not change.
        pub next: Option<M>,
        pub rejection: Option<M::Rejection>,
        /// In the order the decision emitted them.
        pub outgoing: Vec<Leaving>,
        pub timers: Vec<TimerOp<M>>,
    }

    /// A command after `Dispatch`, with its types erased so that one outbox holds all.
    /// No format here: `hk-core` stays without a serializer, and the driver serializes
    /// through what `Builder::machine` and `Builder::executor` registered for the type.
    pub enum Leaving {
        Route { machine: TypeId, to: To, event: Box<dyn Any> },
        Execute { payload_type: TypeId, payload: Box<dyn Any> },
    }

    pub enum To {
        Key(u128),
        /// `M::Name`, still typed; the driver takes its `postcard` bytes.
        Name(Box<dyn Any>),
    }

    pub enum TimerOp<M: Machine> {
        Schedule(M::Timer, Instant),
        Cancel(M::Timer),
    }

    pub enum StepError {
        Malformed(MalformedDecision),
        InconsistentLog,
    }

    /// Facts for a step answered by the driver: the driver reads rows through `Lookup`,
    /// `hk-query` builds `Rows` from them. `Needs` gives its queries to the driver one by
    /// one, and `Facts` is built from the answers.
    pub trait Lookup {
        /// Keys and decoded rows of one collection whose column equals the value, in key
        /// order. Rows come back decoded by what `Builder::indexed` registered.
        fn rows(&mut self, collection: TypeId, column: &'static str, value: ColumnValue)
        -> Result<Vec<(u128, Box<dyn Any>)>, LookupFailed>;
    }

    /// Moves here from `hk-query` (today `sealed::Encoded`), because `Lookup` needs it.
    pub enum ColumnValue {
        Raw(u128),
        Bool(bool),
    }

    /// `FactQuery` gets a second answer: the one from stored rows. Its meaning is still
    /// `answer_in` (D16); the driver test compares the two on random data.
    pub trait FactQuery: 'static {
        type Answer: 'static;
        fn same(&self, other: &Self) -> bool;
        fn answer_in(&self, memory: &Memory<'_>) -> Self::Answer;
        fn answer_from(&self, lookup: &mut dyn Lookup) -> Result<Self::Answer, LookupFailed>;
    }

    /// [F6] Keys and IDs deserialize from their decimal string, as they serialize. The
    /// shell has to turn a key a client sends back (`/sessions/123`) into a `Key<T>`.
    /// Issuing a new key stays with the driver; a key from a client is checked by the
    /// kernel like any other input (whose session is it, D21).
    impl<'de, T> serde::Deserialize<'de> for Key<T> {}
}

mod hk_query_changes {
    //! [F5] The driver must know every column of a collection to index it at write
    //! time. A column appears today only inside queries, so `Indexed` lists them.

    pub trait Indexed: Lifecycle {
        type Row: 'static;
        fn row(&self) -> Option<Self::Row>;
        /// Every column a query may look up by. A query by a column not listed here is a
        /// kernel error, like an undeclared fact; `hk-check` finds it statically.
        fn columns() -> Columns<Self::Row>;
    }

    // In the kernel, next to the row:
    //
    // fn columns() -> Columns<SessionRow> {
    //     Columns::of(OWNER)
    // }
}

// =====================================================================================
// 3. The SQLite schema
// =====================================================================================

// One schema for every kernel: machines are rows, not tables [F8]. Keys are 16-byte
// big-endian blobs, so byte order is numeric order and `ORDER BY key` matches the
// reference (D49). Stored kernel data is JSON [F1].
//
// CREATE TABLE entity (
//     machine TEXT NOT NULL, key BLOB NOT NULL,
//     version INTEGER NOT NULL, state TEXT NOT NULL,
//     PRIMARY KEY (machine, key));
//
// CREATE TABLE name (                       -- D51
//     machine TEXT NOT NULL, name BLOB NOT NULL, key BLOB NOT NULL,
//     PRIMARY KEY (machine, name));
//
// CREATE TABLE row (                        -- D49: the row, and its columns below
//     machine TEXT NOT NULL, key BLOB NOT NULL, row TEXT NOT NULL,
//     PRIMARY KEY (machine, key));
// CREATE TABLE row_column (
//     machine TEXT NOT NULL, column TEXT NOT NULL, value BLOB NOT NULL, key BLOB NOT NULL,
//     PRIMARY KEY (machine, column, value, key));
//
// CREATE TABLE input (                      -- the input log (D31, D32)
//     uid BLOB PRIMARY KEY,                 -- a second event with this UID is dropped
//     machine TEXT NOT NULL, key BLOB NOT NULL,
//     event TEXT NOT NULL, facts TEXT NOT NULL, now INTEGER NOT NULL,
//     outcome TEXT NOT NULL);               -- done / rejected, for the record
//
// CREATE TABLE outbox (                     -- D23
//     seq INTEGER PRIMARY KEY AUTOINCREMENT,
//     produced_at INTEGER NOT NULL,         -- step time of the source step (D43)
//     source_machine TEXT NOT NULL, source_key BLOB NOT NULL,
//     kind TEXT NOT NULL,                   -- route / execute
//     target TEXT NOT NULL,                 -- machine or payload name
//     target_key BLOB, target_name BLOB,    -- for a route
//     body TEXT NOT NULL,                   -- the event or the payload
//     attempts INTEGER NOT NULL DEFAULT 0, not_before INTEGER,
//     stuck TEXT);                          -- [F4]
//
// CREATE TABLE timer (                      -- D22: one per (entity, timer name)
//     machine TEXT NOT NULL, key BLOB NOT NULL, timer TEXT NOT NULL,
//     due INTEGER NOT NULL, seq INTEGER NOT NULL,   -- seq orders timers due together
//     PRIMARY KEY (machine, key, timer));
//
// A step, in one `BEGIN IMMEDIATE` transaction [F3]:
//   input.uid exists? -> Duplicate
//   load entity (or none) -> answer `needs` through `Lookup` -> `__driver::step`
//   -> write entity with version + 1, row and columns, input, outbox, timers -> COMMIT.
// A routed event's step also deletes its outbox entry, in the same transaction, so a
// route is delivered exactly once; a timer's step deletes the timer row.

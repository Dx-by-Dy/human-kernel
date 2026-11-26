//! The public API: building the driver, sending events, reading for contracts.

use std::any::TypeId;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use hk_core::__driver::{Decided, entity_key_from_raw, event_uid_from_raw, id_from_raw, key_from_raw, lookup};
use hk_core::{Duration, EventUid, FactQuery, Id, Instant, Key, LookupFailed, Machine, Named, Payload};
use hk_query::Indexed;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::clock::Clock;
use crate::error::DriverError;
use crate::ids::{blob, derived, random};
use crate::registry::{Registry, collection_entry, decode, executor_entry, machine_entry, named_entry};
use crate::schema::SCHEMA;
use crate::step::{RowsRead, Source, key_of_name, step_in};
use crate::{Stored, StoredMachine};

/// The driver: steps, the outbox, timers and queries over one SQLite database. It is
/// `Send + Sync` and every call blocks; share it between threads behind an `Arc`.
pub struct Driver {
    pub(crate) inner: Inner,
}

/// Everything the driver holds. Steps run one at a time behind the connection lock and,
/// across processes, inside `BEGIN IMMEDIATE` transactions (D58, item 3).
pub(crate) struct Inner {
    pub conn: Mutex<Connection>,
    pub registry: Registry,
    pub clock: Box<dyn Clock>,
    /// Whether steps write the "why" trace (D65).
    pub trace: bool,
}

impl Inner {
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic is caught inside a step and its transaction rolled back, so a poisoned
        // lock holds a consistent connection.
        self.conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// What the driver must know before it starts. This is wiring, written in the shell.
pub struct Builder {
    path: std::path::PathBuf,
    clock: Box<dyn Clock>,
    registry: Registry,
    errors: Vec<String>,
    trace: bool,
}

impl Driver {
    /// Opens or creates the database at `path` once `start` is called.
    pub fn open(path: impl AsRef<Path>, clock: impl Clock) -> Builder {
        Builder {
            path: path.as_ref().to_owned(),
            clock: Box::new(clock),
            registry: Registry::default(),
            errors: Vec::new(),
            trace: false,
        }
    }
}

impl Builder {
    /// A machine whose entities the driver stores. `name` is its name in the database:
    /// renaming it orphans the stored entities (D58, item 7).
    pub fn machine<M: StoredMachine>(self, name: &'static str) -> Self {
        self.add_machine::<M>(name, machine_entry::<M>(name))
    }

    /// A named machine (D51). Names are stored as their `postcard` bytes (D57).
    pub fn named<M: StoredMachine + Named>(self, name: &'static str) -> Self {
        self.add_machine::<M>(name, named_entry::<M>(name))
    }

    /// A collection (D49): after each step the driver stores the row and the columns
    /// `Indexed::columns` lists. Its machine is registered with `machine` or `named`.
    pub fn indexed<M: StoredMachine + Indexed<Row: Stored>>(mut self) -> Self {
        if self.registry.collections.insert(TypeId::of::<M>(), collection_entry::<M>()).is_some() {
            self.errors.push(format!("the collection {} is registered twice", std::any::type_name::<M>()));
        }
        self
    }

    /// The executor of one payload type: one executor per kind of command. It runs
    /// outside any transaction and must be idempotent. `Ok(reply)` closes the command:
    /// the reply is a step committed together with removing the command from the outbox.
    /// `Err(Retry)` is a transient failure; the driver runs the executor again later.
    pub fn executor<P: Payload + Stored>(
        mut self,
        name: &'static str,
        run: impl Fn(Delivery<P>) -> Result<Reply, Retry> + Send + Sync + 'static,
    ) -> Self {
        let type_id = TypeId::of::<P>();
        let clash = self.registry.executor_names.insert(name, type_id).is_some()
            | self.registry.executors.insert(type_id, executor_entry(name, run)).is_some();
        if clash {
            self.errors.push(format!("the executor {name:?} or its payload type is registered twice"));
        }
        self
    }

    /// Writes the "why" trace of every step (D65): which builder the decision used, the
    /// rules it named with `because` and where its commands went. Off by default. It is
    /// a separate table, so switching it changes neither the input log nor the steps.
    pub fn trace(mut self) -> Self {
        self.trace = true;
        self
    }

    fn add_machine<M: 'static>(mut self, name: &'static str, entry: crate::registry::MachineEntry) -> Self {
        let type_id = TypeId::of::<M>();
        let clash = self.registry.machine_names.insert(name, type_id).is_some()
            | self.registry.machines.insert(type_id, entry).is_some();
        if clash {
            self.errors.push(format!("the machine {name:?} or its type is registered twice"));
        }
        self
    }

    /// Creates the schema, checks that stored data names only registered machines and
    /// executors, decodes every stored state and rewrites every row and its columns
    /// (D58, item 5). Fails if stored data no longer passes the kernel's decoders: that
    /// needs a migration.
    pub fn start(self) -> Result<Driver, DriverError> {
        if let Some(error) = self.errors.into_iter().next() {
            return Err(DriverError::Wiring(error));
        }
        for collection in self.registry.collections.keys() {
            if !self.registry.machines.contains_key(collection) {
                return Err(DriverError::Wiring("a collection whose machine is not registered".into()));
            }
        }
        let conn = Connection::open(&self.path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        let inner = Inner { conn: Mutex::new(conn), registry: self.registry, clock: self.clock, trace: self.trace };
        let driver = Driver { inner };
        driver.restore()?;
        Ok(driver)
    }
}

impl Driver {
    fn restore(&self) -> Result<(), DriverError> {
        let inner = &self.inner;
        let mut conn = inner.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let named = "SELECT machine FROM entity UNION SELECT machine FROM timer UNION SELECT machine FROM name
                     UNION SELECT target FROM outbox WHERE kind = 'route'";
        for machine in tx.prepare(named)?.query_map([], |row| row.get::<_, String>(0))? {
            inner.registry.machine_named(&machine?)?;
        }
        for executor in tx
            .prepare("SELECT DISTINCT target FROM outbox WHERE kind = 'execute'")?
            .query_map([], |row| row.get::<_, String>(0))?
        {
            let executor = executor?;
            if !inner.registry.executor_names.contains_key(executor.as_str()) {
                return Err(DriverError::Wiring(format!(
                    "stored commands go to the executor {executor:?}, which is not registered"
                )));
            }
        }
        for entry in inner.registry.machines.values() {
            (entry.restore_all)(inner, &tx)?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---- identifiers (D44, D58 item 6) -------------------------------------------------

    /// A key nobody has: 128 random bits.
    pub fn new_key<T>(&self) -> Key<T> {
        key_from_raw(random())
    }

    pub fn new_id<T>(&self) -> Id<T> {
        id_from_raw(random())
    }

    /// A fresh UID, for an event nobody will send again.
    pub fn new_uid(&self) -> EventUid {
        event_uid_from_raw(random())
    }

    /// The UID of an event that may arrive again: a webhook by the provider's event ID,
    /// a request by the client's idempotency key. The same source and ID give the same
    /// UID, so the second delivery is dropped (D31).
    pub fn uid_of(&self, source: &str, external_id: &str) -> EventUid {
        event_uid_from_raw(derived(source, external_id))
    }

    /// The step time a step would get now.
    pub fn now(&self) -> Instant {
        self.inner.clock.now()
    }

    // ---- steps ---------------------------------------------------------------------------

    /// Runs one step for an event the shell sends directly and returns once it is
    /// committed. Routed events and commands it produces wait in the outbox for
    /// `run_steps` and `run_commands`.
    pub fn send<M: StoredMachine>(&self, uid: EventUid, to: M::Key, event: M::Event) -> Result<Sent<M>, DriverError> {
        self.in_transaction(|conn| step_in::<M>(&self.inner, conn, uid, to, event, Source::Direct))
    }

    /// `send` for the named entity with this name (D51).
    pub fn send_named<M: StoredMachine + Named>(
        &self,
        uid: EventUid,
        to: M::Name,
        event: M::Event,
    ) -> Result<Sent<M>, DriverError> {
        let name = postcard::to_allocvec(&to).map_err(|error| DriverError::data("a name", error))?;
        self.in_transaction(|conn| {
            let machine = self.inner.registry.name_of::<M>()?;
            let key = key_of_name(conn, machine, &name, true)?
                .ok_or_else(|| DriverError::Data("a name without a key".into()))?;
            step_in::<M>(&self.inner, conn, uid, entity_key_from_raw(key), event, Source::Direct)
        })
    }

    pub(crate) fn in_transaction<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, DriverError>,
    ) -> Result<T, DriverError> {
        let mut conn = self.inner.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = work(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    // ---- reading, for contracts ----------------------------------------------------------

    /// The committed state of one entity, for a contract function of the kernel.
    pub fn state<M: StoredMachine>(&self, key: M::Key) -> Result<Option<M>, DriverError> {
        let conn = self.inner.lock();
        let machine = self.inner.registry.name_of::<M>()?;
        let raw = hk_core::__driver::entity_key_to_raw(key);
        let state: Option<String> = conn
            .query_row("SELECT state FROM entity WHERE machine = ?1 AND key = ?2", params![machine, blob(raw)], |row| {
                row.get(0)
            })
            .optional()?;
        state.map(|state| decode::<M>(&state)).transpose()
    }

    /// The state of the named entity with this name, if it exists.
    pub fn state_named<M: StoredMachine + Named>(&self, name: &M::Name) -> Result<Option<M>, DriverError> {
        let bytes = postcard::to_allocvec(name).map_err(|error| DriverError::data("a name", error))?;
        let key = {
            let conn = self.inner.lock();
            key_of_name(&conn, self.inner.registry.name_of::<M>()?, &bytes, false)?
        };
        match key {
            Some(key) => self.state::<M>(entity_key_from_raw(key)),
            None => Ok(None),
        }
    }

    /// The "why" trace of one entity, in the order of its steps (D65). Empty if the
    /// driver was not built with `trace`, and without the steps from before it was.
    pub fn trace_of<M: StoredMachine>(&self, key: M::Key) -> Result<Vec<Why>, DriverError> {
        let conn = self.inner.lock();
        let machine = self.inner.registry.name_of::<M>()?;
        let raw = hk_core::__driver::entity_key_to_raw(key);
        let mut select = conn.prepare(
            "SELECT t.uid, i.now, t.decided, t.rules, t.commands FROM trace t JOIN input i ON i.uid = t.uid
             WHERE i.machine = ?1 AND i.key = ?2 ORDER BY t.seq",
        )?;
        let mut rows = select.query(params![machine, blob(raw)])?;
        let mut trace = Vec::new();
        while let Some(row) = rows.next()? {
            let uid = crate::ids::from_blob(&row.get::<_, Vec<u8>>(0)?)
                .ok_or_else(|| DriverError::Data("a malformed event UID".into()))?;
            let decided: String = row.get(2)?;
            let list =
                |text: String| serde_json::from_str::<Vec<String>>(&text).map_err(|e| DriverError::data("a trace", e));
            trace.push(Why {
                uid: event_uid_from_raw(uid),
                at: Instant::from_seconds(row.get(1)?),
                decided: decided_from(&decided)?,
                rules: list(row.get(3)?)?,
                commands: list(row.get(4)?)?,
            });
        }
        Ok(trace)
    }

    /// The answer to a query from stored rows, as a contract gets it (D51, item 4). Facts
    /// of a step are answered by the same code.
    pub fn answer<Q: FactQuery>(&self, query: Q) -> Result<Q::Answer, DriverError> {
        let conn = self.inner.lock();
        let mut rows = RowsRead { registry: &self.inner.registry, conn: &conn, read: Vec::new(), failure: None };
        let answer = query.answer_from(&mut lookup(&mut rows));
        answer.map_err(|LookupFailed| rows.failure.unwrap_or_else(|| DriverError::Data("a query failed".into())))
    }
}

/// One step in the "why" trace (D65).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Why {
    pub uid: EventUid,
    /// The step time.
    pub at: Instant,
    pub decided: Decided,
    /// The rules the decision named with `because`, in order.
    pub rules: Vec<String>,
    /// Where each command went, in order: the registered name of the receiving machine
    /// or of the executor.
    pub commands: Vec<String>,
}

fn decided_from(text: &str) -> Result<Decided, DriverError> {
    [Decided::Record, Decided::NoChange, Decided::Ignore, Decided::Reject]
        .into_iter()
        .find(|decided| decided.as_str() == text)
        .ok_or_else(|| DriverError::Data(format!("an unknown outcome {text:?} in the trace")))
}

/// How a step ended for the sender.
pub enum Sent<M: Machine> {
    /// Committed: a change, an ignore, or effects without a change.
    Done,
    /// Refused. Only the input log entry was stored.
    Rejected(M::Rejection),
    /// An event with this UID was already processed; nothing happened.
    Duplicate,
}

/// One command handed to its executor.
pub struct Delivery<P> {
    pub(crate) payload: P,
    pub(crate) attempt: u32,
}

impl<P> Delivery<P> {
    pub fn payload(&self) -> &P {
        &self.payload
    }

    /// Which attempt this is, from 1. The executor decides when to give up and reply
    /// with a failure event: the budget is infrastructure, what a failure means is the
    /// kernel's (D22).
    pub fn attempt(&self) -> u32 {
        self.attempt
    }
}

/// What an executor reports back: one event for one entity, or nothing. The driver
/// gives the event a UID derived from the outbox entry, so a command executed twice
/// replies once (D58, item 10).
pub struct Reply(pub(crate) Option<ReplyStep>);

pub(crate) type ReplyStep = Box<dyn FnOnce(&Inner, &Connection, EventUid) -> Result<(), DriverError>>;

impl Reply {
    pub fn to<M: StoredMachine>(key: M::Key, event: M::Event) -> Self {
        Self(Some(Box::new(move |inner, conn, uid| {
            step_in::<M>(inner, conn, uid, key, event, Source::Reply).map(|_| ())
        })))
    }

    pub fn to_named<M: StoredMachine + Named>(name: M::Name, event: M::Event) -> Self {
        Self(Some(Box::new(move |inner, conn, uid| {
            let bytes = postcard::to_allocvec(&name).map_err(|error| DriverError::data("a name", error))?;
            let machine = inner.registry.name_of::<M>()?;
            let key = key_of_name(conn, machine, &bytes, true)?
                .ok_or_else(|| DriverError::Data("a name without a key".into()))?;
            step_in::<M>(inner, conn, uid, entity_key_from_raw(key), event, Source::Reply).map(|_| ())
        })))
    }

    /// The command needs no answer, such as an email that was sent.
    pub fn nothing() -> Self {
        Self(None)
    }
}

/// A transient failure: run the command again after `after`.
pub struct Retry {
    pub after: Duration,
}

/// How much background work a call did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Progress {
    pub done: usize,
}

/// An outbox entry or a timer the driver stopped on because the kernel failed on it
/// (D58, item 4). Deliveries to the same entity wait behind it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stuck {
    /// What is stuck, such as `route #12 to "order"` or `timer of "order"`.
    pub entry: String,
    pub error: String,
}

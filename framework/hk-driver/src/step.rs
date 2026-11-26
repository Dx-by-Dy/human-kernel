//! One step inside a transaction the caller opened and commits (D58, item 3).
//!
//! The step itself is `hk_core::__driver::step`, the same function the simulator runs.
//! Here is only what surrounds it: the duplicate check, loading the state, the facts
//! from stored rows, and storing everything the step produced.

use std::any::{Any, TypeId};
use std::panic::{AssertUnwindSafe, catch_unwind};

use hk_core::__driver::{
    ColumnValue, Decided, Leaving, RowSource, StoredRows, TimerOp, To, entity_key_to_raw, event_uid_to_raw, facts_from,
    lookup, step,
};
use hk_core::{EventUid, Input, LookupFailed};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::StoredMachine;
use crate::driver::{Inner, Sent};
use crate::error::{DriverError, KernelError};
use crate::ids::{blob, from_blob, random};
use crate::registry::{Registry, decode};

/// Who sent the event, which decides what a rejection means.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// The shell, which gets the rejection back.
    Direct,
    /// An executor's reply: a rejection is recorded and goes nowhere.
    Reply,
    /// A routed event or a timer: a rejection has no sender and is a kernel error.
    Routed,
    Timer,
}

pub(crate) fn step_in<M: StoredMachine>(
    inner: &Inner,
    conn: &Connection,
    uid: EventUid,
    key: M::Key,
    event: M::Event,
    source: Source,
) -> Result<Sent<M>, DriverError> {
    let machine = inner.registry.name_of::<M>()?;
    let uid_blob = blob(event_uid_to_raw(uid));
    let duplicate = conn.query_row("SELECT 1 FROM input WHERE uid = ?1", params![uid_blob], |_| Ok(())).optional()?;
    if duplicate.is_some() {
        return Ok(Sent::Duplicate);
    }

    let raw_key = entity_key_to_raw(key);
    let stored: Option<(i64, String)> = conn
        .query_row(
            "SELECT version, state FROM entity WHERE machine = ?1 AND key = ?2",
            params![machine, blob(raw_key)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (version, current) = match stored {
        Some((version, state)) => (version, Some(decode::<M>(&state)?)),
        None => (0, None),
    };
    let event_text = serde_json::to_string(&event).map_err(|error| DriverError::data("an event", error))?;
    let now = inner.clock.now();

    // Facts are answered from stored rows before the step (D31). Everything from here
    // to the end of the step is kernel code, so a panic is caught and nothing committed.
    let mut rows = RowsRead { registry: &inner.registry, conn, read: Vec::new(), failure: None };
    let stepped = catch_unwind(AssertUnwindSafe(|| {
        let facts = facts_from(M::needs(&key, &event), &mut lookup(&mut rows));
        facts.map(|facts| step(current, Input { uid, key, event, facts, now }))
    }));
    let stepped = match stepped {
        Ok(Ok(Ok(stepped))) => stepped,
        Ok(Ok(Err(error))) => return Err(KernelError::from(error).into()),
        Ok(Err(LookupFailed)) => {
            return Err(rows.failure.unwrap_or_else(|| DriverError::Data("a query failed".into())));
        }
        Err(panic) => return Err(KernelError::Panicked(panic_message(panic.as_ref())).into()),
    };

    let outcome = match (&stepped.rejection, source) {
        (None, _) => "done",
        (Some(_), Source::Direct | Source::Reply) => "rejected",
        (Some(_), Source::Routed | Source::Timer) => return Err(KernelError::RejectedWithoutSender.into()),
    };
    conn.execute(
        "INSERT INTO input (uid, machine, key, event, facts, now, outcome) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            uid_blob,
            machine,
            blob(raw_key),
            event_text,
            Value::Array(rows.read).to_string(),
            now.seconds(),
            outcome
        ],
    )?;
    if let Some(reason) = stepped.rejection {
        if inner.trace {
            write_trace(conn, &uid_blob, stepped.decided, &stepped.rules, &[])?;
        }
        return Ok(Sent::Rejected(reason));
    }

    if let (true, Some(state)) = (stepped.changed, &stepped.state) {
        let text = serde_json::to_string(state).map_err(|error| DriverError::data("a state", error))?;
        conn.execute(
            "INSERT INTO entity (machine, key, version, state) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (machine, key) DO UPDATE SET version = excluded.version, state = excluded.state",
            params![machine, blob(raw_key), version.saturating_add(1), text],
        )?;
        if let Some(collection) = inner.registry.collections.get(&TypeId::of::<M>()) {
            (collection.write_row)(conn, machine, raw_key, state)?;
        }
    }

    let mut commands = Vec::new();
    for leaving in stepped.outgoing {
        commands.push(store_leaving(&inner.registry, conn, machine, raw_key, now.seconds(), leaving)?);
    }
    if inner.trace {
        write_trace(conn, &uid_blob, stepped.decided, &stepped.rules, &commands)?;
    }
    for timer in stepped.timers {
        match timer {
            TimerOp::Schedule(timer, due) => {
                let text = serde_json::to_string(&timer).map_err(|error| DriverError::data("a timer", error))?;
                conn.execute(
                    "INSERT INTO timer (machine, key, timer, due, seq, stuck)
                     VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(seq), 0) + 1 FROM timer), NULL)
                     ON CONFLICT (machine, key, timer) DO UPDATE SET due = excluded.due, seq = excluded.seq, stuck = NULL",
                    params![machine, blob(raw_key), text, due.seconds()],
                )?;
            }
            TimerOp::Cancel(timer) => {
                let text = serde_json::to_string(&timer).map_err(|error| DriverError::data("a timer", error))?;
                conn.execute(
                    "DELETE FROM timer WHERE machine = ?1 AND key = ?2 AND timer = ?3",
                    params![machine, blob(raw_key), text],
                )?;
            }
        }
    }
    Ok(Sent::Done)
}

/// One step of the "why" trace (D65).
fn write_trace(
    conn: &Connection,
    uid: &[u8],
    decided: Decided,
    rules: &[&'static str],
    commands: &[&'static str],
) -> Result<(), DriverError> {
    conn.execute(
        "INSERT INTO trace (uid, decided, rules, commands) VALUES (?1, ?2, ?3, ?4)",
        params![uid, decided.as_str(), json!(rules).to_string(), json!(commands).to_string()],
    )?;
    Ok(())
}

/// A routed event or a command into the outbox, in the order the decision emitted it.
/// Returns the name of the target, for the trace.
fn store_leaving(
    registry: &Registry,
    conn: &Connection,
    machine: &str,
    key: u128,
    now: i64,
    leaving: Leaving,
) -> Result<&'static str, DriverError> {
    let (kind, target, target_key, target_name, body) = match leaving {
        Leaving::Route(route) => {
            let entry = registry.machine(route.machine())?;
            let (to, event) = route.into_parts();
            let (target_key, target_name) = match to {
                To::Key(raw) => (Some(blob(raw).to_vec()), None),
                To::Name(name) => {
                    let encode = entry.encode_name.ok_or_else(|| {
                        DriverError::Wiring(format!("the machine {:?} is routed to by name, but not named", entry.name))
                    })?;
                    (None, Some(encode(name.as_ref())?))
                }
            };
            ("route", entry.name, target_key, target_name, (entry.encode_event)(event.as_ref())?)
        }
        Leaving::Execute(payload, _) => {
            let entry = registry
                .executors
                .get(&payload.as_ref().type_id())
                .ok_or_else(|| DriverError::Wiring("a command has no registered executor".into()))?;
            ("execute", entry.name, None, None, (entry.encode)(payload.as_ref())?)
        }
    };
    conn.execute(
        "INSERT INTO outbox (produced_at, source_machine, source_key, kind, target, target_key, target_name, body)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![now, machine, blob(key), kind, target, target_key, target_name, body],
    )?;
    Ok(target)
}

/// The key of a name of a named entity (D51). The first time a name is seen and
/// `issue` is set, it gets a new key.
pub(crate) fn key_of_name(
    conn: &Connection,
    machine: &str,
    name: &[u8],
    issue: bool,
) -> Result<Option<u128>, DriverError> {
    let found: Option<Vec<u8>> = conn
        .query_row("SELECT key FROM name WHERE machine = ?1 AND name = ?2", params![machine, name], |row| row.get(0))
        .optional()?;
    match (found, issue) {
        (Some(key), _) => Ok(from_blob(&key)),
        (None, false) => Ok(None),
        (None, true) => {
            let key = random();
            conn.execute(
                "INSERT INTO name (machine, name, key) VALUES (?1, ?2, ?3)",
                params![machine, name, blob(key)],
            )?;
            Ok(Some(key))
        }
    }
}

pub(crate) fn column_blob(value: ColumnValue) -> Vec<u8> {
    match value {
        ColumnValue::Raw(raw) => blob(raw).to_vec(),
        ColumnValue::Bool(value) => vec![u8::from(value)],
    }
}

/// Stored rows for queries: facts of a step and answers for contracts (D49). Keeps what
/// it read for the input log, and the error behind a failed lookup.
pub(crate) struct RowsRead<'a> {
    pub registry: &'a Registry,
    pub conn: &'a Connection,
    pub read: Vec<Value>,
    pub failure: Option<DriverError>,
}

impl RowsRead<'_> {
    fn read_rows(
        &mut self,
        collection: TypeId,
        column: &'static str,
        value: ColumnValue,
    ) -> Result<StoredRows, DriverError> {
        let entry = self
            .registry
            .collections
            .get(&collection)
            .ok_or_else(|| DriverError::Wiring("a query reads a collection that is not registered".into()))?;
        if !(entry.contains)(column) {
            return Err(KernelError::UnlistedColumn(column).into());
        }
        let machine = self.registry.machine(collection)?.name;
        let mut select = self.conn.prepare(
            "SELECT r.key, r.row FROM row_column c JOIN row r ON r.machine = c.machine AND r.key = c.key
             WHERE c.machine = ?1 AND c.column = ?2 AND c.value = ?3 ORDER BY c.key",
        )?;
        let mut stored = select.query(params![machine, column, column_blob(value)])?;
        let mut found = Vec::new();
        let mut recorded = Vec::new();
        while let Some(row) = stored.next()? {
            let key =
                from_blob(&row.get::<_, Vec<u8>>(0)?).ok_or_else(|| DriverError::Data("a malformed key".into()))?;
            let text: String = row.get(1)?;
            found.push((key, (entry.decode_row)(&text)?));
            recorded.push(json!([key.to_string(), text]));
        }
        let value = match value {
            ColumnValue::Raw(raw) => json!(raw.to_string()),
            ColumnValue::Bool(value) => json!(value),
        };
        self.read.push(json!({ "collection": machine, "column": column, "value": value, "rows": recorded }));
        Ok(found)
    }
}

impl RowSource for RowsRead<'_> {
    fn rows(
        &mut self,
        collection: TypeId,
        column: &'static str,
        value: ColumnValue,
    ) -> Result<StoredRows, LookupFailed> {
        self.read_rows(collection, column, value).map_err(|error| {
            self.failure = Some(error);
            LookupFailed
        })
    }
}

pub(crate) fn panic_message(panic: &(dyn Any + Send)) -> String {
    match (panic.downcast_ref::<&str>(), panic.downcast_ref::<String>()) {
        (Some(message), _) => (*message).to_owned(),
        (None, Some(message)) => message.clone(),
        (None, None) => "a panic without a message".to_owned(),
    }
}

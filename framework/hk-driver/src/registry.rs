//! What the shell registered: machines, collections and executors, by type and by the
//! name they are stored under (D58, item 7).
//!
//! A step hands routed events and commands over with their types erased (D58, item 2).
//! Each entry keeps functions written for its type, so the driver can encode, decode and
//! run them without knowing the type.

use std::any::{Any, TypeId};
use std::collections::HashMap;

use hk_core::__driver::entity_key_from_raw;
use hk_core::Named;
use hk_core::{EventUid, Instant, Payload};
use hk_query::Indexed;
use rusqlite::{Connection, params};

use crate::driver::{Delivery, Inner, Reply, Retry};
use crate::error::DriverError;
use crate::ids::blob;
use crate::step::{Source, step_in};
use crate::{Stored, StoredMachine};

#[derive(Default)]
pub(crate) struct Registry {
    pub machines: HashMap<TypeId, MachineEntry>,
    pub machine_names: HashMap<&'static str, TypeId>,
    pub collections: HashMap<TypeId, CollectionEntry>,
    pub executors: HashMap<TypeId, ExecutorEntry>,
    pub executor_names: HashMap<&'static str, TypeId>,
}

pub(crate) struct MachineEntry {
    pub name: &'static str,
    /// The event of a routed event, from `Any` to JSON.
    pub encode_event: fn(&dyn Any) -> Result<String, DriverError>,
    /// The name of a named entity, from `Any` to its `postcard` bytes.
    pub encode_name: Option<EncodeName>,
    /// Runs a stored routed event as a step of the entity with this key.
    pub deliver: fn(&Inner, &Connection, u128, &str, EventUid) -> Result<(), DriverError>,
    /// Runs a stored timer as a step of the entity with this key.
    pub fire: FireTimer,
    /// At start: decodes every stored state and rewrites its row (D58, item 5).
    pub restore_all: fn(&Inner, &Connection) -> Result<(), DriverError>,
}

pub(crate) struct CollectionEntry {
    pub contains: fn(&str) -> bool,
    /// Rewrites the row and columns of one entity from its state.
    pub write_row: fn(&Connection, &str, u128, &dyn Any) -> Result<(), DriverError>,
    pub decode_row: fn(&str) -> Result<Box<dyn Any>, DriverError>,
}

pub(crate) struct ExecutorEntry {
    pub name: &'static str,
    pub encode: fn(&dyn Any) -> Result<String, DriverError>,
    /// Decodes the payload and runs the executor on it.
    pub run: RunExecutor,
}

type EncodeName = fn(&dyn Any) -> Result<Vec<u8>, DriverError>;
/// The key of the entity, the stored timer and its due time.
type FireTimer = fn(&Inner, &Connection, u128, &str, Instant, EventUid) -> Result<(), DriverError>;

/// The stored payload and the attempt number in; the executor's answer out, or the
/// error of decoding the payload.
type RunExecutor = Box<dyn Fn(&str, u32) -> Result<Result<Reply, Retry>, DriverError> + Send + Sync>;

impl Registry {
    pub fn machine(&self, machine: TypeId) -> Result<&MachineEntry, DriverError> {
        self.machines
            .get(&machine)
            .ok_or_else(|| DriverError::Wiring("a route goes to a machine that is not registered".into()))
    }

    pub fn machine_named(&self, name: &str) -> Result<&MachineEntry, DriverError> {
        self.machine_names.get(name).and_then(|machine| self.machines.get(machine)).ok_or_else(|| {
            DriverError::Wiring(format!("stored data names the machine {name:?}, which is not registered"))
        })
    }

    pub fn name_of<M: 'static>(&self) -> Result<&'static str, DriverError> {
        self.machines
            .get(&TypeId::of::<M>())
            .map(|entry| entry.name)
            .ok_or_else(|| DriverError::Wiring(format!("the machine {} is not registered", std::any::type_name::<M>())))
    }
}

// ---- entries, written once per type ---------------------------------------------------

pub(crate) fn machine_entry<M: StoredMachine>(name: &'static str) -> MachineEntry {
    MachineEntry {
        name,
        encode_event: encode::<M::Event>,
        encode_name: None,
        deliver: deliver::<M>,
        fire: fire::<M>,
        restore_all: restore_all::<M>,
    }
}

pub(crate) fn named_entry<M: StoredMachine + Named>(name: &'static str) -> MachineEntry {
    MachineEntry { encode_name: Some(encode_name::<M>), ..machine_entry::<M>(name) }
}

pub(crate) fn collection_entry<M: Indexed<Row: Stored>>() -> CollectionEntry {
    CollectionEntry {
        contains: |column| M::columns().contains(column),
        write_row: write_row::<M>,
        decode_row: decode_row::<M>,
    }
}

pub(crate) fn executor_entry<P: Payload + Stored>(
    name: &'static str,
    run: impl Fn(Delivery<P>) -> Result<Reply, Retry> + Send + Sync + 'static,
) -> ExecutorEntry {
    ExecutorEntry {
        name,
        encode: encode::<P>,
        run: Box::new(move |body, attempt| {
            let payload = decode::<P>(body)?;
            Ok(run(Delivery { payload, attempt }))
        }),
    }
}

pub(crate) fn encode<T: Stored>(value: &dyn Any) -> Result<String, DriverError> {
    let value = value.downcast_ref::<T>().ok_or_else(|| DriverError::Data("a value of another type".into()))?;
    serde_json::to_string(value).map_err(|error| DriverError::data(std::any::type_name::<T>(), error))
}

pub(crate) fn decode<T: Stored>(text: &str) -> Result<T, DriverError> {
    serde_json::from_str(text).map_err(|error| DriverError::data(std::any::type_name::<T>(), error))
}

fn encode_name<M: Named>(name: &dyn Any) -> Result<Vec<u8>, DriverError> {
    let name = name.downcast_ref::<M::Name>().ok_or_else(|| DriverError::Data("a name of another type".into()))?;
    postcard::to_allocvec(name).map_err(|error| DriverError::data("a name", error))
}

fn deliver<M: StoredMachine>(
    inner: &Inner,
    conn: &Connection,
    key: u128,
    event: &str,
    uid: EventUid,
) -> Result<(), DriverError> {
    let event = decode::<M::Event>(event)?;
    step_in::<M>(inner, conn, uid, entity_key_from_raw(key), event, Source::Routed).map(|_| ())
}

fn fire<M: StoredMachine>(
    inner: &Inner,
    conn: &Connection,
    key: u128,
    timer: &str,
    due: Instant,
    uid: EventUid,
) -> Result<(), DriverError> {
    let event = M::fired(decode::<M::Timer>(timer)?, due);
    step_in::<M>(inner, conn, uid, entity_key_from_raw(key), event, Source::Timer).map(|_| ())
}

fn restore_all<M: StoredMachine>(inner: &Inner, conn: &Connection) -> Result<(), DriverError> {
    let name = inner.registry.name_of::<M>()?;
    let collection = inner.registry.collections.get(&TypeId::of::<M>());
    let mut select = conn.prepare("SELECT key, state FROM entity WHERE machine = ?1")?;
    let mut stored = select.query(params![name])?;
    while let Some(entity) = stored.next()? {
        let key: Vec<u8> = entity.get(0)?;
        let state = decode::<M>(&entity.get::<_, String>(1)?)?;
        if let (Some(collection), Some(key)) = (collection, crate::ids::from_blob(&key)) {
            (collection.write_row)(conn, name, key, &state)?;
        }
    }
    Ok(())
}

fn write_row<M: Indexed<Row: Stored>>(
    conn: &Connection,
    machine: &str,
    key: u128,
    state: &dyn Any,
) -> Result<(), DriverError> {
    let state = state.downcast_ref::<M>().ok_or_else(|| DriverError::Data("a state of another type".into()))?;
    let key = blob(key);
    conn.execute("DELETE FROM row WHERE machine = ?1 AND key = ?2", params![machine, key])?;
    conn.execute("DELETE FROM row_column WHERE machine = ?1 AND key = ?2", params![machine, key])?;
    let Some(row) = state.row() else { return Ok(()) };
    let text = serde_json::to_string(&row).map_err(|error| DriverError::data("a row", error))?;
    conn.execute("INSERT INTO row (machine, key, row) VALUES (?1, ?2, ?3)", params![machine, key, text])?;
    for (column, value) in M::columns().values(&row) {
        conn.execute(
            "INSERT INTO row_column (machine, column, value, key) VALUES (?1, ?2, ?3, ?4)",
            params![machine, column, crate::step::column_blob(value), key],
        )?;
    }
    Ok(())
}

fn decode_row<M: Indexed<Row: Stored>>(text: &str) -> Result<Box<dyn Any>, DriverError> {
    decode::<M::Row>(text).map(|row| Box::new(row) as Box<dyn Any>)
}

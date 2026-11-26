//! The SQLite schema: one for every kernel, machines are rows, not tables (D58, item 8).
//!
//! Keys are 16-byte big-endian blobs. Kernel data (states, rows, events, payloads,
//! timers) is JSON text.

pub(crate) const SCHEMA: &str = "
PRAGMA journal_mode = WAL;

CREATE TABLE IF NOT EXISTS entity (
    machine TEXT NOT NULL,
    key BLOB NOT NULL,
    version INTEGER NOT NULL,
    state TEXT NOT NULL,
    PRIMARY KEY (machine, key));

-- One key per name of a named entity (D51).
CREATE TABLE IF NOT EXISTS name (
    machine TEXT NOT NULL,
    name BLOB NOT NULL,
    key BLOB NOT NULL,
    PRIMARY KEY (machine, name));

-- What queries see of an entity (D49), and the columns they look up by.
CREATE TABLE IF NOT EXISTS row (
    machine TEXT NOT NULL,
    key BLOB NOT NULL,
    row TEXT NOT NULL,
    PRIMARY KEY (machine, key));
CREATE TABLE IF NOT EXISTS row_column (
    machine TEXT NOT NULL,
    column TEXT NOT NULL,
    value BLOB NOT NULL,
    key BLOB NOT NULL,
    PRIMARY KEY (machine, column, value, key));

-- The input log (D31, D32). A second event with the same UID is dropped.
CREATE TABLE IF NOT EXISTS input (
    uid BLOB PRIMARY KEY,
    machine TEXT NOT NULL,
    key BLOB NOT NULL,
    event TEXT NOT NULL,
    facts TEXT NOT NULL,
    now INTEGER NOT NULL,
    outcome TEXT NOT NULL);

-- The why trace (D65), only when the driver was built with `trace`: what each step
-- decided and why. Kept apart from the input log, so the flag changes neither the log
-- nor how a step runs. seq is the order of steps.
CREATE TABLE IF NOT EXISTS trace (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    uid BLOB NOT NULL UNIQUE REFERENCES input (uid),
    decided TEXT NOT NULL,
    rules TEXT NOT NULL,
    commands TEXT NOT NULL);

-- The outbox (D23): routed events and commands, in the order of their steps.
CREATE TABLE IF NOT EXISTS outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    produced_at INTEGER NOT NULL,
    source_machine TEXT NOT NULL,
    source_key BLOB NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('route', 'execute')),
    target TEXT NOT NULL,
    target_key BLOB,
    target_name BLOB,
    body TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    not_before INTEGER,
    stuck TEXT);
-- Routed events and commands are each read in order.
CREATE INDEX IF NOT EXISTS outbox_kind ON outbox (kind, seq);

-- One timer per entity and timer name (D22); seq orders timers due at one instant.
CREATE TABLE IF NOT EXISTS timer (
    machine TEXT NOT NULL,
    key BLOB NOT NULL,
    timer TEXT NOT NULL,
    due INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    stuck TEXT,
    PRIMARY KEY (machine, key, timer));
CREATE INDEX IF NOT EXISTS timer_due ON timer (due, seq);
-- The next seq is MAX(seq) + 1.
CREATE INDEX IF NOT EXISTS timer_seq ON timer (seq);
";

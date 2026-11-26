//! Probe machines for the driver's tests and its bench. The kernel rules do not apply
//! here: this is a test of the framework, not a kernel. Each user takes what it needs.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hk_core::{
    Decision, Dispatch, Duration, Identity, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Named, Needs,
    Never, Outgoing, Payload, Value, Witness, ignore, no_change, record, reject,
};
use hk_driver::{Builder, Driver, ManualClock, Reply, Retry, Sent};
use hk_query::{Column, Columns, Indexed, Query};
use serde::{Deserialize, Serialize};

// ---- a probe that records what happens to it -------------------------------------------

pub enum Thing {}
pub enum Person {}
pub enum Goods {}
pub enum Badges {}

#[derive(Serialize, Deserialize)]
pub struct Probe {
    pub notes: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub enum ProbeEvent {
    Note(String),
    /// `count` notes of `length` characters in one step: a big state at once.
    Fill(u32, u32),
    /// `count` routed notes to another probe from one step: a backlog at once.
    RelayMany(Key<Thing>, u32),
    Refuse,
    Remind(Instant),
    Forget,
    Fired(Tick, Instant),
    Relay(Key<Thing>, String),
    RelayRefuse(Key<Thing>),
    Say(String),
    Spoken(String),
    Mark(Label, String),
    /// Notes how many items a person has, read as a fact.
    Count(Key<Person>),
    /// Reads the same fact without declaring it.
    Peek(Key<Person>),
    Panic,
    Malformed,
}
pub use ProbeEvent::*;

pub enum ProbeCommand {
    NoteOther(Key<Thing>, String),
    RefuseOther(Key<Thing>),
    Speak(Words),
    MarkBadge(Label, String),
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tick {
    Tick,
}
impl Identity for Tick {}

#[derive(Debug)]
pub struct Refused;

#[derive(Serialize, Deserialize)]
pub struct Words {
    pub to: Key<Thing>,
    pub text: String,
}
impl Witness for Words {}
impl Payload for Words {}

impl Machine for Probe {
    type Key = Key<Thing>;
    type Event = ProbeEvent;
    type Change = Vec<String>;
    type Command = ProbeCommand;
    type Timer = Tick;
    type Rejection = Refused;

    fn fired(timer: Tick, due: Instant) -> ProbeEvent {
        Fired(timer, due)
    }

    fn needs(_key: &Key<Thing>, event: &ProbeEvent) -> Needs {
        match event {
            Count(person) => Needs::query(items_of(*person)),
            _ => Needs::nothing(),
        }
    }
}

pub fn probe_decides(input: Input<Probe>) -> Decision<Probe> {
    match input.event {
        Note(note) => record(vec![note]).because("R-NOTE-1"),
        Fill(count, length) => record(vec!["x".repeat(length as usize); count as usize]),
        RelayMany(other, count) => {
            no_change().emit_each((0..count).map(|n| ProbeCommand::NoteOther(other, n.to_string())))
        }
        Refuse => reject(Refused).because("R-REFUSE-1"),
        Remind(at) => no_change().schedule(Tick::Tick, at),
        Forget => no_change().cancel(Tick::Tick),
        // A kernel may compare the due time with the step time (D59, item 8).
        Fired(Tick::Tick, due) => match input.now.seconds() - due.seconds() {
            0 => record(vec!["tick".into()]),
            late => record(vec![format!("tick late by {late}")]),
        },
        Relay(other, note) => {
            no_change().because("R-RELAY-1").because("R-NOTE-1").emit(ProbeCommand::NoteOther(other, note))
        }
        RelayRefuse(other) => no_change().emit(ProbeCommand::RefuseOther(other)),
        Say(text) => no_change().emit(ProbeCommand::Speak(Words { to: input.key, text })),
        Spoken(text) => record(vec![format!("spoken {text}")]),
        Mark(label, mark) => no_change().emit(ProbeCommand::MarkBadge(label, mark)),
        Count(person) | Peek(person) => record(vec![format!("count {}", input.facts.get(&items_of(person)).len())]),
        Panic => panic!("the probe panics"),
        Malformed => ignore().emit(ProbeCommand::NoteOther(input.key, "lost".into())),
    }
}

impl Lifecycle for Probe {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        probe_decides(input)
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        probe_decides(input)
    }

    fn created(notes: Vec<String>) -> Result<Self, InconsistentLog> {
        Ok(Probe { notes })
    }

    fn evolve(mut self, notes: Vec<String>) -> Result<Self, InconsistentLog> {
        self.notes.extend(notes);
        Ok(self)
    }
}

impl Dispatch for Probe {
    fn dispatch(command: ProbeCommand) -> Outgoing {
        match command {
            ProbeCommand::NoteOther(other, note) => Outgoing::route::<Probe>(other, Note(note)),
            ProbeCommand::RefuseOther(other) => Outgoing::route::<Probe>(other, Refuse),
            ProbeCommand::Speak(words) => Outgoing::execute(words),
            ProbeCommand::MarkBadge(label, mark) => Outgoing::route_named::<Badge>(label, BadgeEvent::Mark(mark)),
        }
    }
}

// ---- items: a collection ------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
pub struct Item {
    pub owner: Key<Person>,
    pub status: Status,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub enum Status {
    Open,
    Closed,
    Withdrawn,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub enum ItemEvent {
    Open(Key<Person>),
    Close,
    Withdraw,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ItemRow {
    pub owner: Key<Person>,
    pub open: bool,
}

pub const OWNER: Column<ItemRow, Key<Person>> = Column::new("owner", |row| row.owner);
pub const OPEN: Column<ItemRow, bool> = Column::new("open", |row| row.open);
/// Not in `columns`: a query by it is a kernel error.
pub const UNLISTED: Column<ItemRow, bool> = Column::new("unlisted", |row| row.open);

pub fn items_of(person: Key<Person>) -> Query<Item> {
    Query::by(OWNER, person)
}

impl Machine for Item {
    type Key = Key<Goods>;
    type Event = ItemEvent;
    type Change = ItemEvent;
    type Command = Never;
    type Timer = Never;
    type Rejection = Never;

    fn fired(timer: Never, _due: Instant) -> ItemEvent {
        match timer {}
    }
}

impl Lifecycle for Item {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            ItemEvent::Open(_) => record(input.event),
            ItemEvent::Close | ItemEvent::Withdraw => ignore(),
        }
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match input.event {
            ItemEvent::Open(_) => ignore(),
            ItemEvent::Close | ItemEvent::Withdraw => record(input.event),
        }
    }

    fn created(change: ItemEvent) -> Result<Self, InconsistentLog> {
        match change {
            ItemEvent::Open(owner) => Ok(Item { owner, status: Status::Open }),
            ItemEvent::Close | ItemEvent::Withdraw => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: ItemEvent) -> Result<Self, InconsistentLog> {
        match change {
            ItemEvent::Open(_) => Err(InconsistentLog),
            ItemEvent::Close => Ok(Item { status: Status::Closed, ..self }),
            ItemEvent::Withdraw => Ok(Item { status: Status::Withdrawn, ..self }),
        }
    }
}

impl Dispatch for Item {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
    }
}

impl Indexed for Item {
    type Row = ItemRow;

    fn row(&self) -> Option<ItemRow> {
        match self.status {
            Status::Open => Some(ItemRow { owner: self.owner, open: true }),
            Status::Closed => Some(ItemRow { owner: self.owner, open: false }),
            Status::Withdrawn => None,
        }
    }

    fn columns() -> Columns<ItemRow> {
        Columns::of(OWNER).and(OPEN)
    }
}

// ---- a stock: a resource entity -----------------------------------------------------------

#[derive(Serialize, Deserialize)]
pub struct Stock {
    pub left: u32,
}

#[derive(Serialize, Deserialize)]
pub enum StockEvent {
    Fill(u32),
    Take,
}

#[derive(Debug)]
pub struct Empty;

impl Machine for Stock {
    type Key = Key<Goods>;
    type Event = StockEvent;
    type Change = u32;
    type Command = Never;
    type Timer = Never;
    type Rejection = Empty;

    fn fired(timer: Never, _due: Instant) -> StockEvent {
        match timer {}
    }
}

impl Lifecycle for Stock {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            StockEvent::Fill(left) => record(left),
            StockEvent::Take => reject(Empty),
        }
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (input.event, self.left.checked_sub(1)) {
            (StockEvent::Fill(left), _) => record(left),
            (StockEvent::Take, Some(left)) => record(left),
            (StockEvent::Take, None) => reject(Empty),
        }
    }

    fn created(left: u32) -> Result<Self, InconsistentLog> {
        Ok(Stock { left })
    }

    fn evolve(self, left: u32) -> Result<Self, InconsistentLog> {
        Ok(Stock { left })
    }
}

impl Dispatch for Stock {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
    }
}

// ---- a badge: a named entity --------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
pub struct Label(pub String);
impl Value for Label {}

#[derive(Serialize, Deserialize)]
pub struct Badge {
    pub holder: String,
    pub marks: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub enum BadgeEvent {
    Claim(String),
    Mark(String),
}

pub enum BadgeChange {
    Claimed(String),
    Marked(String),
}

#[derive(Debug)]
pub struct Taken;

impl Machine for Badge {
    type Key = Key<Badges>;
    type Event = BadgeEvent;
    type Change = BadgeChange;
    type Command = Never;
    type Timer = Never;
    type Rejection = Taken;

    fn fired(timer: Never, _due: Instant) -> BadgeEvent {
        match timer {}
    }
}

impl Named for Badge {
    type Name = Label;
}

impl Lifecycle for Badge {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            BadgeEvent::Claim(holder) => record(BadgeChange::Claimed(holder)),
            BadgeEvent::Mark(_) => ignore(),
        }
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match input.event {
            BadgeEvent::Claim(_) => reject(Taken),
            BadgeEvent::Mark(mark) => record(BadgeChange::Marked(mark)),
        }
    }

    fn created(change: BadgeChange) -> Result<Self, InconsistentLog> {
        match change {
            BadgeChange::Claimed(holder) => Ok(Badge { holder, marks: Vec::new() }),
            BadgeChange::Marked(_) => Err(InconsistentLog),
        }
    }

    fn evolve(mut self, change: BadgeChange) -> Result<Self, InconsistentLog> {
        match change {
            BadgeChange::Claimed(_) => Err(InconsistentLog),
            BadgeChange::Marked(mark) => {
                self.marks.push(mark);
                Ok(self)
            }
        }
    }
}

impl Dispatch for Badge {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
    }
}

// ---- helpers ------------------------------------------------------------------------------

pub const START: i64 = 1_800_000_000;

pub fn at(seconds: i64) -> Instant {
    Instant::from_seconds(START + seconds)
}

/// A fresh database file in `dir`.
pub fn database_in(dir: &Path, test: &str) -> PathBuf {
    let path = dir.join(format!("hk-driver-{test}-{}.db", std::process::id()));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    path
}

/// What the executor of `Words` saw, in order.
pub type Heard = Arc<Mutex<Vec<String>>>;

pub fn start(path: &Path, clock: &ManualClock, heard: &Heard) -> Driver {
    builder(path, clock, heard).start().unwrap()
}

/// The wiring of the probe machines, before `start`.
pub fn builder(path: &Path, clock: &ManualClock, heard: &Heard) -> Builder {
    let heard = heard.clone();
    Driver::open(path, clock.clone())
        .machine::<Probe>("probe")
        .machine::<Item>("item")
        .machine::<Stock>("stock")
        .named::<Badge>("badge")
        .indexed::<Item>()
        .executor::<Words>("words", move |delivery| {
            let words = delivery.payload();
            heard.lock().unwrap().push(format!("{} (attempt {})", words.text, delivery.attempt()));
            match (words.text.as_str(), delivery.attempt()) {
                ("flaky", 1) => Err(Retry { after: Duration::seconds(5) }),
                ("stubborn", _) => Err(Retry { after: Duration::seconds(0) }),
                ("quiet", _) => Ok(Reply::nothing()),
                _ => Ok(Reply::to::<Probe>(words.to, Spoken(words.text.clone()))),
            }
        })
}

pub fn fresh_in(dir: &Path, test: &str) -> (Driver, ManualClock, Heard, PathBuf) {
    let path = database_in(dir, test);
    let clock = ManualClock::starting_at(at(0));
    let heard = Heard::default();
    let driver = start(&path, &clock, &heard);
    (driver, clock, heard, path)
}

pub fn send(driver: &Driver, to: Key<Thing>, event: ProbeEvent) -> Sent<Probe> {
    driver.send::<Probe>(driver.new_uid(), to, event).unwrap()
}

pub fn notes(driver: &Driver, probe: Key<Thing>) -> Vec<String> {
    driver.state::<Probe>(probe).unwrap().map(|probe| probe.notes).unwrap_or_default()
}

pub fn sql(path: &Path, statement: &str) {
    rusqlite::Connection::open(path).unwrap().execute_batch(statement).unwrap();
}

//! Tests of the query layer and its reference answer, on a probe machine: tickets of a
//! help desk. The kernel rules do not apply here: this is a test of the framework.

use hk_core::testing::{Sim, local};
use hk_core::{
    Decision, Dispatch, Id, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Needs, Never, Outgoing, ignore,
    record,
};
use hk_query::{Column, Columns, Indexed, Query};

enum Person {}
enum Tickets {}
enum Queue {}

/// A ticket: who opened it, in which queue, and whether it is still open. A withdrawn
/// ticket is in no collection.
struct Ticket {
    owner: Key<Person>,
    queue: Id<Queue>,
    status: Status,
}

#[derive(Clone, Copy)]
enum Status {
    Open,
    Closed,
    Withdrawn,
}

enum TicketEvent {
    Open(Key<Person>, Id<Queue>),
    Close,
    Withdraw,
}

impl Machine for Ticket {
    type Key = Key<Tickets>;
    type Event = TicketEvent;
    type Change = TicketEvent;
    type Command = Never;
    type Timer = Never;
    type Rejection = Never;

    fn fired(timer: Never, _due: Instant) -> TicketEvent {
        match timer {}
    }
}

impl Lifecycle for Ticket {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            TicketEvent::Open(..) => record(input.event),
            TicketEvent::Close | TicketEvent::Withdraw => ignore(),
        }
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        record(input.event)
    }

    fn created(change: TicketEvent) -> Result<Self, InconsistentLog> {
        match change {
            TicketEvent::Open(owner, queue) => Ok(Ticket { owner, queue, status: Status::Open }),
            TicketEvent::Close | TicketEvent::Withdraw => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: TicketEvent) -> Result<Self, InconsistentLog> {
        match change {
            TicketEvent::Open(..) => Err(InconsistentLog),
            TicketEvent::Close => Ok(Ticket { status: Status::Closed, ..self }),
            TicketEvent::Withdraw => Ok(Ticket { status: Status::Withdrawn, ..self }),
        }
    }
}

impl Dispatch for Ticket {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
    }
}

struct TicketRow {
    owner: Key<Person>,
    queue: Id<Queue>,
    open: bool,
}

impl Indexed for Ticket {
    type Row = TicketRow;

    fn row(&self) -> Option<TicketRow> {
        match self.status {
            Status::Open => Some(TicketRow { owner: self.owner, queue: self.queue, open: true }),
            Status::Closed => Some(TicketRow { owner: self.owner, queue: self.queue, open: false }),
            Status::Withdrawn => None,
        }
    }

    fn columns() -> Columns<TicketRow> {
        Columns::of(OWNER).and(QUEUE).and(OPEN)
    }
}

const OWNER: Column<TicketRow, Key<Person>> = Column::new("owner", |row| row.owner);
const QUEUE: Column<TicketRow, Id<Queue>> = Column::new("queue", |row| row.queue);
const OPEN: Column<TicketRow, bool> = Column::new("open", |row| row.open);

/// A person's tally of their open tickets: a decision that reads a query answer as a
/// fact (D56).
struct Tally(usize);

enum TallyEvent {
    Count,
}

fn open_tickets_of(person: Key<Person>) -> Query<Ticket> {
    Query::by(OWNER, person)
}

impl Machine for Tally {
    type Key = Key<Person>;
    type Event = TallyEvent;
    type Change = usize;
    type Command = Never;
    type Timer = Never;
    type Rejection = Never;

    fn fired(timer: Never, _due: Instant) -> TallyEvent {
        match timer {}
    }

    fn needs(person: &Key<Person>, event: &TallyEvent) -> Needs {
        match event {
            TallyEvent::Count => Needs::query(open_tickets_of(*person)),
        }
    }
}

impl Lifecycle for Tally {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        record(input.facts.get(&open_tickets_of(input.key)).len())
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        record(input.facts.get(&open_tickets_of(input.key)).len())
    }

    fn created(count: usize) -> Result<Self, InconsistentLog> {
        Ok(Tally(count))
    }

    fn evolve(self, count: usize) -> Result<Self, InconsistentLog> {
        Ok(Tally(count))
    }
}

impl Dispatch for Tally {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
    }
}

fn desk() -> (Sim, Key<Person>, Key<Person>, Id<Queue>) {
    let mut sim = Sim::starting_at(local("2026-01-01 10:00", 0));
    let anna = sim.new_key::<Person>();
    let boris = sim.new_key::<Person>();
    let queue = sim.new_id::<Queue>();
    (sim, anna, boris, queue)
}

fn open(sim: &mut Sim, owner: Key<Person>, queue: Id<Queue>) -> Key<Tickets> {
    let ticket = sim.new_key::<Tickets>();
    sim.accept::<Ticket>(ticket, TicketEvent::Open(owner, queue));
    ticket
}

fn keys(sim: &Sim, query: Query<Ticket>) -> Vec<Key<Tickets>> {
    sim.answer(query).iter().map(|(key, _)| key).collect()
}

fn sorted(mut keys: Vec<Key<Tickets>>) -> Vec<Key<Tickets>> {
    keys.sort();
    keys
}

#[test]
fn a_lookup_finds_the_entities_whose_column_equals_the_value() {
    let (mut sim, anna, boris, queue) = desk();
    let first = open(&mut sim, anna, queue);
    open(&mut sim, boris, queue);
    let second = open(&mut sim, anna, queue);
    assert_eq!(keys(&sim, Query::<Ticket>::by(OWNER, anna)), sorted(vec![first, second]));
}

#[test]
fn the_answer_is_in_key_order() {
    let (mut sim, anna, _, queue) = desk();
    let opened: Vec<Key<Tickets>> = (0..6).map(|_| open(&mut sim, anna, queue)).collect();
    let answer = keys(&sim, Query::<Ticket>::by(OWNER, anna));
    assert_eq!(answer, sorted(opened.clone()));
    // The simulator issues keys in a pseudo-random order, so this is not issue order.
    assert_ne!(answer, opened);
}

#[test]
fn an_entity_without_a_row_is_not_in_the_collection() {
    let (mut sim, anna, _, queue) = desk();
    let kept = open(&mut sim, anna, queue);
    let withdrawn = open(&mut sim, anna, queue);
    sim.accept::<Ticket>(withdrawn, TicketEvent::Withdraw);
    assert_eq!(keys(&sim, Query::<Ticket>::by(OWNER, anna)), vec![kept]);
}

#[test]
fn the_answer_follows_the_current_states() {
    let (mut sim, anna, boris, queue) = desk();
    let annas = open(&mut sim, anna, queue);
    let boriss = open(&mut sim, boris, queue);
    assert_eq!(keys(&sim, Query::<Ticket>::by(OPEN, true)), sorted(vec![annas, boriss]));
    sim.accept::<Ticket>(annas, TicketEvent::Close);
    assert_eq!(keys(&sim, Query::<Ticket>::by(OPEN, true)), vec![boriss]);
    assert_eq!(keys(&sim, Query::<Ticket>::by(OPEN, false)), vec![annas]);
}

#[test]
fn an_id_column_is_looked_up_like_a_key() {
    let (mut sim, anna, _, queue) = desk();
    let other_queue = sim.new_id::<Queue>();
    let here = open(&mut sim, anna, queue);
    open(&mut sim, anna, other_queue);
    assert_eq!(keys(&sim, Query::<Ticket>::by(QUEUE, queue)), vec![here]);
}

#[test]
fn an_answer_carries_the_rows() {
    let (mut sim, anna, boris, queue) = desk();
    open(&mut sim, anna, queue);
    open(&mut sim, boris, queue);
    let answer = sim.answer(Query::<Ticket>::by(OWNER, boris));
    assert_eq!(answer.len(), 1);
    assert!(answer.iter().all(|(_, row)| row.owner == boris && row.open));
}

#[test]
fn a_lookup_with_no_match_is_empty() {
    let (mut sim, anna, boris, queue) = desk();
    open(&mut sim, anna, queue);
    assert!(sim.answer(Query::<Ticket>::by(OWNER, boris)).is_empty());
}

#[test]
fn a_decision_reads_a_query_answer_as_a_fact() {
    let (mut sim, anna, boris, queue) = desk();
    open(&mut sim, anna, queue);
    open(&mut sim, anna, queue);
    open(&mut sim, boris, queue);
    sim.accept::<Tally>(anna, TallyEvent::Count);
    assert_eq!(sim.state::<Tally>(anna).map(|tally| tally.0), Some(2));
}

/// Not in `Ticket::columns`: the driver would have no index for it (D58).
const UNLISTED: Column<TicketRow, bool> = Column::new("unlisted", |row| row.open);

#[test]
#[should_panic(expected = "does not list")]
fn a_query_by_an_unlisted_column_fails() {
    let (sim, ..) = desk();
    let _ = sim.answer(Query::<Ticket>::by(UNLISTED, true));
}

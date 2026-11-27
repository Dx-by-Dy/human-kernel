//! Facts (D31, D51, D56): what a step knows of other entities.
//!
//! A machine declares in `Machine::needs` which queries an event needs. The driver
//! answers them before the step, binds the answers to the event UID and records them,
//! so a replayed step gets the same facts. The decision reads an answer by the same
//! query: `input.facts.get(&query)`.
//!
//! The queries are `hk-query`'s, and this crate does not depend on it. So queries and
//! answers are kept here with their types erased, and `FactQuery` is how `hk-query`
//! plugs in. A query has two answers: the reference one over the entities in memory,
//! which gives its meaning, and the one from the rows the driver stored (D49, D58).

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::any::{Any, TypeId};

use crate::machine::Lifecycle;

/// A query whose answer a step can get as a fact: `hk_query::Query` implements it. A
/// kernel never implements it.
pub trait FactQuery: 'static {
    type Answer: 'static;

    /// Whether two queries are the same query: same collection, column and value.
    fn same(&self, other: &Self) -> bool;

    /// The reference answer over the entities in memory (D16).
    fn answer_in(&self, memory: &Memory<'_>) -> Self::Answer;

    /// The answer from the rows the driver stored. It must equal the reference answer;
    /// the driver's tests compare the two on random data.
    fn answer_from(&self, lookup: &mut Lookup<'_>) -> Result<Self::Answer, LookupFailed>;
}

/// The value of a column, as a query keeps it and the driver looks it up (D48).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColumnValue {
    /// A key or an ID.
    Raw(u128),
    Bool(bool),
}

/// Raw keys and decoded rows, in key order: `M::Row` inside `Any`.
pub type StoredRows = Vec<(u128, Box<dyn Any>)>;

/// Where stored rows come from. The driver implements it.
pub trait RowSource {
    /// Keys and rows of one collection whose column equals the value, in key order.
    /// Each row comes back decoded, as `M::Row` inside `Any`.
    fn rows(
        &mut self,
        collection: TypeId,
        column: &'static str,
        value: ColumnValue,
    ) -> Result<StoredRows, LookupFailed>;
}

/// The stored rows a query reads. Only the framework builds one, so the shell cannot
/// hand a query rows of its own (D16).
pub struct Lookup<'a> {
    source: &'a mut dyn RowSource,
}

impl<'a> Lookup<'a> {
    pub(crate) fn new(source: &'a mut dyn RowSource) -> Self {
        Self { source }
    }

    /// See `RowSource::rows`.
    pub fn rows(
        &mut self,
        collection: TypeId,
        column: &'static str,
        value: ColumnValue,
    ) -> Result<StoredRows, LookupFailed> {
        self.source.rows(collection, column, value)
    }
}

/// The driver could not answer a query. The driver keeps what went wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LookupFailed;

/// The entities the simulator holds, read-only, for answering a query in memory. Only
/// the framework builds one.
pub struct Memory<'a> {
    /// One table per machine type: `BTreeMap<M::Key, M>`.
    tables: &'a BTreeMap<TypeId, Box<dyn Any>>,
}

impl<'a> Memory<'a> {
    // Only the simulator holds entities in memory.
    #[cfg_attr(not(feature = "testing"), allow(dead_code))]
    pub(crate) fn new(tables: &'a BTreeMap<TypeId, Box<dyn Any>>) -> Self {
        Self { tables }
    }

    /// All entities of one machine, in key order.
    pub fn all<M: Lifecycle>(&self) -> Vec<(M::Key, &'a M)> {
        self.tables
            .get(&TypeId::of::<M>())
            .and_then(|table| table.downcast_ref::<BTreeMap<M::Key, M>>())
            .map(|table| table.iter().map(|(key, state)| (*key, state)).collect())
            .unwrap_or_default()
    }
}

/// The queries one event needs (D51). Most events need none: `Needs::nothing()`.
pub struct Needs {
    queries: Vec<Box<dyn Need>>,
}

impl Needs {
    pub fn nothing() -> Self {
        Self { queries: Vec::new() }
    }

    pub fn query<Q: FactQuery>(query: Q) -> Self {
        Self::nothing().and(query)
    }

    pub fn and<Q: FactQuery>(mut self, query: Q) -> Self {
        self.queries.push(Box::new(query));
        self
    }

    /// The answers over the entities in memory, as the simulator gives them.
    #[cfg_attr(not(feature = "testing"), allow(dead_code))]
    pub(crate) fn answer_in(self, memory: &Memory<'_>) -> Facts {
        Facts { known: self.queries.into_iter().map(|query| query.answer_boxed(memory)).collect() }
    }

    /// The answers from stored rows, as the driver gives them.
    pub(crate) fn answer_from(self, lookup: &mut Lookup<'_>) -> Result<Facts, LookupFailed> {
        let known = self.queries.into_iter().map(|query| query.answer_stored(lookup)).collect::<Result<_, _>>()?;
        Ok(Facts { known })
    }
}

/// A declared query with its type erased.
trait Need {
    #[cfg_attr(not(feature = "testing"), allow(dead_code))]
    fn answer_boxed(self: Box<Self>, memory: &Memory<'_>) -> Fact;
    fn answer_stored(self: Box<Self>, lookup: &mut Lookup<'_>) -> Result<Fact, LookupFailed>;
}

impl<Q: FactQuery> Need for Q {
    fn answer_boxed(self: Box<Self>, memory: &Memory<'_>) -> Fact {
        let answer = self.answer_in(memory);
        Fact { query: self, answer: Box::new(answer) }
    }

    fn answer_stored(self: Box<Self>, lookup: &mut Lookup<'_>) -> Result<Fact, LookupFailed> {
        let answer = self.answer_from(lookup)?;
        Ok(Fact { query: self, answer: Box::new(answer) })
    }
}

struct Fact {
    query: Box<dyn Any>,
    answer: Box<dyn Any>,
}

/// The answers to the queries a machine declared for an event. Only the framework
/// builds them, so the shell cannot hand a decision facts of its own.
pub struct Facts {
    known: Vec<Fact>,
}

impl Facts {
    /// The answer to a query declared for this event in `needs`. Two queries are the
    /// same when their descriptions are equal, so the decision writes the same call as
    /// `needs`: `input.facts.get(&orders_of(customer))`.
    ///
    /// Asking for a query that was not declared is a kernel error (D51): the simulator
    /// fails the test, and the driver does not commit the step. `hk-check` reports it
    /// before that.
    pub fn get<Q: FactQuery>(&self, query: &Q) -> &Q::Answer {
        let declared = self.known.iter().find_map(|fact| {
            let asked = fact.query.downcast_ref::<Q>()?;
            match asked.same(query) {
                true => fact.answer.downcast_ref::<Q::Answer>(),
                false => None,
            }
        });
        match declared {
            Some(answer) => answer,
            None => undeclared(),
        }
    }
}

/// A decision asked for a query its machine did not declare: an error of the kernel,
/// like a rejection without a sender (D45, item 4). The driver catches it and does not
/// commit the step.
#[allow(clippy::panic)]
fn undeclared() -> ! {
    panic!("a decision asked for a query that `needs` did not declare for this event")
}

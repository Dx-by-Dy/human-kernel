//! Queries of human-kernel (D16, D48, D49).
//!
//! Not a query language: a query is a lookup in one collection by equality of one
//! column, and its answer is the rows found, in key order. Counts, sums and other
//! calculations over an answer are kernel code. The layer grows only when a
//! requirement needs it, each extension by its own decision (D48).
//!
//! - [`Indexed`]: a machine whose entities form a collection; its `row` is what queries
//!   see of one entity, its `columns` what queries may look up by.
//! - [`Column`]: a field of a row that a query looks up by.
//! - [`Query`]: the lookup itself, data the kernel writes and a human reads.
//! - [`Rows`]: the answer. Only the query executor builds it, so neither the shell nor
//!   a test can hand the kernel rows of its own.
//!
//! An answer goes to a contract (`sim.answer(query)` in a scenario) or, declared in
//! `Machine::needs`, to a decision as a fact (D56). `Query` implements `hk::FactQuery`:
//! its reference answer over the entities in memory gives a query its meaning.

#![no_std]
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic
)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::any::TypeId;

use hk_core::__driver::{ColumnValue, entity_key_from_raw};
use hk_core::{FactQuery, Id, Key, Lifecycle, Lookup, LookupFailed, Memory};

/// A machine whose entities form a collection that queries read (D16).
///
/// The row is what queries see of one entity. The kernel computes it from the state,
/// and a human reads that function like any other: it decides what is visible to
/// queries. `None` keeps the entity out of the collection, such as a deleted one.
///
/// The fields of a row that no query looks up by are ordinary kernel values.
pub trait Indexed: Lifecycle {
    type Row: 'static;

    fn row(&self) -> Option<Self::Row>;

    /// Every column a query may look up by: the driver stores and indexes these after
    /// each step (D58). A query by a column not listed here is a kernel error.
    fn columns() -> Columns<Self::Row>;
}

/// A field of a row that a query looks up by: a name for the driver and how to read
/// it. The kernel writes these next to the row type:
///
/// ```ignore
/// pub const OWNER: Column<OrderRow, Key<Customer>> = Column::new("owner", |row| row.owner);
/// ```
pub struct Column<R, V> {
    /// The driver stores and indexes the column under this name (step 4 of D37).
    name: &'static str,
    read: fn(&R) -> V,
}

impl<R, V: Scalar> Column<R, V> {
    pub const fn new(name: &'static str, read: fn(&R) -> V) -> Self {
        Self { name, read }
    }
}

/// The columns of a collection, as `Indexed::columns` lists them:
/// `Columns::of(OWNER).and(OPEN)`.
pub struct Columns<R> {
    listed: Vec<(&'static str, Reader<R>)>,
}

/// How to read one column of a row, with the column's type erased.
type Reader<R> = Box<dyn Fn(&R) -> ColumnValue>;

impl<R: 'static> Columns<R> {
    pub fn of<V: Scalar>(column: Column<R, V>) -> Self {
        Self { listed: Vec::new() }.and(column)
    }

    pub fn and<V: Scalar>(mut self, column: Column<R, V>) -> Self {
        let read = column.read;
        self.listed.push((column.name, Box::new(move |row| read(row).encode())));
        self
    }

    /// Whether a query may look up by this column.
    pub fn contains(&self, name: &str) -> bool {
        self.listed.iter().any(|(listed, _)| *listed == name)
    }

    /// The names and values of all columns of a row, for the driver to store.
    pub fn values(&self, row: &R) -> Vec<(&'static str, ColumnValue)> {
        self.listed.iter().map(|(name, read)| (*name, read(row))).collect()
    }
}

/// What a column can hold: `Key<T>`, `Id<T>` or `bool`, compared by equality only.
/// Sealed. No text, no numbers, no NULL: nothing where a database and memory could
/// disagree (D16). Keys and IDs have no order a query could ask about.
pub trait Scalar: Copy + Eq + sealed::Sealed + 'static {}

impl<T: 'static> Scalar for Key<T> {}
impl<T: 'static> Scalar for Id<T> {}
impl Scalar for bool {}

mod sealed {
    use hk_core::__driver::{ColumnValue, id_to_raw, key_to_raw};

    /// The value of a column as a query keeps it and the driver looks it up: to compare
    /// two queries, and to find the rows.
    pub trait Sealed {
        fn encode(self) -> ColumnValue;
    }

    impl<T> Sealed for hk_core::Key<T> {
        fn encode(self) -> ColumnValue {
            ColumnValue::Raw(key_to_raw(self))
        }
    }

    impl<T> Sealed for hk_core::Id<T> {
        fn encode(self) -> ColumnValue {
            ColumnValue::Raw(id_to_raw(self))
        }
    }

    impl Sealed for bool {
        fn encode(self) -> ColumnValue {
            ColumnValue::Bool(self)
        }
    }
}

/// A query: the entities of one collection whose column equals a value.
///
/// The reference answer (`FactQuery::answer_in`) gives its meaning over the states in
/// memory. The driver runs the same query by an index on the column and is tested
/// against the reference (D16, D58). Two queries are the same query when the
/// collection, the column and the value are the same: that is how a decision finds the
/// fact `needs` declared (D51).
pub struct Query<M: Indexed> {
    column: &'static str,
    value: ColumnValue,
    matches: Matcher<M::Row>,
}

/// Whether a row has the value in the column, with the column's type erased.
type Matcher<R> = Box<dyn Fn(&R) -> bool>;

impl<M: Indexed> Query<M> {
    /// The entities whose `column` equals `value`. The column does not name the
    /// machine, so a query is written as a kernel function that returns `Query<M>`.
    pub fn by<V: Scalar>(column: Column<M::Row, V>, value: V) -> Self {
        let read = column.read;
        Self { column: column.name, value: value.encode(), matches: Box::new(move |row| read(row) == value) }
    }
}

impl<M: Indexed> FactQuery for Query<M> {
    type Answer = Rows<M>;

    fn same(&self, other: &Self) -> bool {
        self.column == other.column && self.value == other.value
    }

    /// The entities with a row whose column equals the value, in key order.
    fn answer_in(&self, memory: &Memory<'_>) -> Rows<M> {
        if !M::columns().contains(self.column) {
            unlisted(self.column);
        }
        let found = memory
            .all::<M>()
            .into_iter()
            .filter_map(|(key, state)| state.row().map(|row| (key, row)))
            .filter(|(_, row)| (self.matches)(row))
            .collect();
        Rows::sorted(found)
    }

    /// The same entities from the rows the driver stored. The driver checks that the
    /// column is listed and keeps the rows in key order.
    fn answer_from(&self, lookup: &mut Lookup<'_>) -> Result<Rows<M>, LookupFailed> {
        let stored = lookup.rows(TypeId::of::<M>(), self.column, self.value)?;
        let found = stored
            .into_iter()
            .map(|(raw, row)| row.downcast::<M::Row>().map(|row| (entity_key_from_raw::<M::Key>(raw), *row)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| LookupFailed)?;
        Ok(Rows::sorted(found))
    }
}

/// A query by a column `Indexed::columns` does not list: an error of the kernel, which
/// the driver could not answer by an index (D58). `hk-check` reports it before that.
#[allow(clippy::panic)]
fn unlisted(column: &str) -> ! {
    panic!("a query looks up by the column {column:?}, which `Indexed::columns` does not list")
}

/// The answer to a query: keys and rows of the entities found, in key order. Key order
/// is fixed but means nothing (D49): where order matters, the kernel sorts by its own
/// fields.
pub struct Rows<M: Indexed> {
    found: Vec<(M::Key, M::Row)>,
}

impl<M: Indexed> Rows<M> {
    /// Only the query executor builds an answer.
    pub(crate) fn sorted(mut found: Vec<(M::Key, M::Row)>) -> Self {
        found.sort_by_key(|(key, _)| *key);
        Self { found }
    }

    pub fn iter(&self) -> impl Iterator<Item = (M::Key, &M::Row)> {
        self.found.iter().map(|(key, row)| (*key, row))
    }

    pub fn len(&self) -> usize {
        self.found.len()
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }
}

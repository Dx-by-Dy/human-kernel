//! Queries of human-kernel (D16, D48, D49).
//!
//! Not a query language: a query is a lookup in one collection by equality of one
//! column, and its answer is the rows found, in key order. Counts, sums and other
//! calculations over an answer are kernel code. The layer grows only when a
//! requirement needs it, each extension by its own decision (D48).
//!
//! - [`Indexed`]: a machine whose entities form a collection; its `row` is what queries
//!   see of one entity.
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

use hk_core::{FactQuery, Id, Key, Lifecycle, Memory};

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

/// What a column can hold: `Key<T>`, `Id<T>` or `bool`, compared by equality only.
/// Sealed. No text, no numbers, no NULL: nothing where a database and memory could
/// disagree (D16). Keys and IDs have no order a query could ask about.
pub trait Scalar: Copy + Eq + sealed::Sealed + 'static {}

impl<T: 'static> Scalar for Key<T> {}
impl<T: 'static> Scalar for Id<T> {}
impl Scalar for bool {}

mod sealed {
    use hk_core::__driver::{id_to_raw, key_to_raw};

    /// The value of a column as the query keeps it: to compare two queries, and for the
    /// driver to look it up (step 4 of D37).
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Encoded {
        Raw(u128),
        Bool(bool),
    }

    pub trait Sealed {
        fn encode(self) -> Encoded;
    }

    impl<T> Sealed for hk_core::Key<T> {
        fn encode(self) -> Encoded {
            Encoded::Raw(key_to_raw(self))
        }
    }

    impl<T> Sealed for hk_core::Id<T> {
        fn encode(self) -> Encoded {
            Encoded::Raw(id_to_raw(self))
        }
    }

    impl Sealed for bool {
        fn encode(self) -> Encoded {
            Encoded::Bool(self)
        }
    }
}

/// A query: the entities of one collection whose column equals a value.
///
/// The reference answer (`FactQuery::answer_in`) gives its meaning over the states in
/// memory. The driver runs the same query by an index on the column and is tested
/// against the reference (D16, step 4 of D37). Two queries are the same query when the
/// collection, the column and the value are the same: that is how a decision finds the
/// fact `needs` declared (D51).
pub struct Query<M: Indexed> {
    column: &'static str,
    value: sealed::Encoded,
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
        let found = memory
            .all::<M>()
            .into_iter()
            .filter_map(|(key, state)| state.row().map(|row| (key, row)))
            .filter(|(_, row)| (self.matches)(row))
            .collect();
        Rows::sorted(found)
    }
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

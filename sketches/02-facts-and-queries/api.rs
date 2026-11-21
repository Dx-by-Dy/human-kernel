//! Imagined framework API for step 3 of the plan (D37, D47).
//!
//! Signatures only. What exists already is `framework/hk-core` from step 2; this file
//! shows only what step 3 adds or changes. The kernel sketch next to it is written
//! against it to judge how facts and queries read before `hk-query` is built.
//!
//! Everything here is general (D46): no notion of the example appears in it. The last
//! section shows a sum over a query answer on an example from another domain.

// =====================================================================================
// hk-core: additions
// =====================================================================================

// ---- named entities (new) ---------------------------------------------------------

/// An entity addressed by a kernel value instead of a key the driver issued: the
/// owner of an email address, the record of an external payment ID.
///
/// The driver keeps one key per name. The first event for a name finds no entity and
/// goes to `decide_new`; later events find it. Two names are the same name when they
/// serialize to the same bytes, so normalizing the value (trimming, lowercasing) is
/// the job of its invariant, not of the driver.
///
/// This is how a value is unique across entities (D26): every claim of the value is
/// a step of one entity, and the driver runs its steps one at a time.
pub trait Named: Machine {
    type Name: Value + serde::Serialize + 'static;
}

impl Outgoing {
    /// An event for the entity with this name (new). Like `route`, it is delivered
    /// through the outbox as a step of its own.
    pub fn route_named<M: Named + Lifecycle + Dispatch>(to: M::Name, event: M::Event) -> Self;
}

// ---- facts (changed) --------------------------------------------------------------

/// The queries the driver runs before a step (D31). Their parameters come from the
/// event and the key of the entity, so the shell does not choose a fact.
///
/// Changed since step 2: `Declares` and `type Facts` are gone, and the declaration
/// moves to `Machine`, because the parameters often include the entity's own key
/// (the sessions of *this* user), and an event does not know it. A machine whose
/// events need nothing does not write this method.
pub trait Machine: Sized + 'static {
    // type Key, Event, Change, Command, Timer, Rejection and fn fired: as in step 2,
    // except that `Event` no longer has to implement `Declares`.

    fn needs(key: &Self::Key, event: &Self::Event) -> Needs {
        Needs::nothing()
    }
}

/// The queries one event needs.
pub struct Needs { /* query descriptions */ }
impl Needs {
    pub fn nothing() -> Self;
    pub fn query<M: Indexed>(query: Query<M>) -> Self;
    pub fn and<M: Indexed>(self, query: Query<M>) -> Self;
}

/// The answers to the queries the machine declared for the event, bound to its UID and written to the
/// input log, so a replayed step gets the same answers.
pub struct Facts { /* answers by query description */ }
impl Facts {
    /// The answer to a query declared for this event. Two queries are the same query when
    /// their descriptions are equal: same collection, column and value.
    ///
    /// Asking for a query that was not declared is a kernel error: the simulator
    /// panics and the driver does not commit the step, like a rejection without a
    /// sender (D45, item 4).
    pub fn get<M: Indexed>(&self, query: &Query<M>) -> &Rows<M>;
}

pub struct Input<M: Machine> {
    pub uid: EventUid,
    pub key: M::Key,
    pub event: M::Event,
    /// Changed since step 2: always `Facts`, empty for an event that needs nothing.
    pub facts: Facts,
    pub now: Instant,
}

/// For machines that have no timers or never refuse (new): `type Timer = Never;`,
/// `type Rejection = Never;`. Step 1 declared such empty enums in each kernel.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Never {}
impl Identity for Never {}

// ---- decisions (addition) ---------------------------------------------------------

impl<M: Machine> Decision<M> {
    /// One command per item (new). For a fan-out whose size the decision does not know
    /// in advance: one route per entity found by a query.
    pub fn emit_each(self, commands: impl IntoIterator<Item = M::Command>) -> Self;
}

// =====================================================================================
// hk-query (new crate, no_std): a thin lookup layer, not a query language (D48)
// =====================================================================================

/// A machine whose entities form a collection that queries can read (D16).
///
/// The row is what queries see of one entity. The kernel computes it from the state,
/// and a human reads that function like any other: it decides what is visible to
/// queries. `None` keeps the entity out of the collection (a deleted session).
///
/// After every committed step the driver stores the row next to the state: its lookup
/// columns, each with an index, and the whole row serialized. An answer is built from
/// stored rows without loading states, so listing sessions does not decode their
/// feeds (D49). The row decoder lives under `__driver`, like witness decoders (D42).
/// The fields of a row that no query looks up by are ordinary kernel values.
pub trait Indexed: Lifecycle {
    type Row: serde::Serialize + 'static;
    fn row(&self) -> Option<Self::Row>;
}

/// A column a query looks up by: a name for SQL and how to read it from the row. The
/// kernel writes these next to the row type:
///
/// ```ignore
/// pub const OWNER: Column<SessionRow, Key<User>> = Column::new("owner", |row| row.owner);
/// ```
pub struct Column<R, V> { /* name, fn(&R) -> V */ }
impl<R, V: Scalar> Column<R, V> {
    pub const fn new(name: &'static str, read: fn(&R) -> V) -> Self;
}

/// What a column can hold. Sealed: `Key<T>`, `Id<T>`, `bool`, compared by equality only.
/// No text, no numbers, no NULL: nothing where SQL and memory could disagree (D16).
pub trait Scalar: Copy + sealed::Sealed {}

/// A query: the entities of one collection whose column equals a value. Data, not
/// code: the reference in this crate gives its meaning over the states in memory, and
/// `hk-driver` runs it as `WHERE column = ? ORDER BY key`, tested against the reference
/// on random data. Counts, sums and other calculations over the answer are kernel
/// code. Anything richer is added when a requirement needs it, by its own decision (D48).
pub struct Query<M: Indexed> { /* column name, encoded value */ }
impl<M: Indexed> Query<M> {
    pub fn by<V: Scalar>(column: Column<M::Row, V>, value: V) -> Self;
}

/// The answer to a query: keys and rows of the entities found, in key order. Only the
/// query executor builds it, so neither the shell nor a test can hand the kernel rows of
/// its own (D16).
///
/// Key order is fixed but means nothing: the simulator issues keys in a pseudo-random
/// order, so a kernel that takes it for creation order fails its scenarios (D49).
/// Where order matters, the kernel sorts by its own fields.
pub struct Rows<M: Indexed> { /* Vec<(M::Key, M::Row)>, in key order */ }
impl<M: Indexed> Rows<M> {
    pub fn iter(&self) -> impl Iterator<Item = (M::Key, &M::Row)>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}

// =====================================================================================
// hk-core::testing: additions
// =====================================================================================

impl Sim {
    /// `send` and `accept` for a named entity.
    pub fn send_named<M: Named + Lifecycle + Dispatch>(
        &mut self,
        name: M::Name,
        event: M::Event,
    ) -> Result<(), M::Rejection>;
    pub fn accept_named<M: Named + Lifecycle + Dispatch>(&mut self, name: M::Name, event: M::Event);
    /// The state of a named entity, if it exists.
    pub fn state_named<M: Named + Lifecycle>(&self, name: &M::Name) -> Option<&M>;

    /// The answer to a query, by the reference interpreter over the current states.
    /// What a contract gets in a scenario; facts of a step are answered the same way.
    pub fn answer<M: Indexed>(&self, query: Query<M>) -> Rows<M>;
}

// =====================================================================================
// Another domain: a sum over the answer (D46, D48)
// =====================================================================================
//
// A lending kernel declines a new loan when the customer already owes too much. The
// fact is the customer's open loans; the sum is a calculation of the kernel:
//
// ```ignore
// impl Indexed for Loan {
//     type Row = LoanRow;
//     fn row(&self) -> Option<LoanRow> {
//         match &self.0 {
//             Open(loan) => Some(LoanRow { borrower: loan.borrower(), owed: loan.owed() }),
//             Repaid(_) | WrittenOff(_) => None,
//         }
//     }
// }
// pub const BORROWER: Column<LoanRow, Key<Customer>> = Column::new("borrower", |row| row.borrower);
//
// #[rule("R-LOAN-3")]
// pub fn open_loans_of(customer: Key<Customer>) -> Query<Loan> {
//     Query::by(BORROWER, customer)
// }
//
// // `None` on overflow: the kernel decides what that means, here "too much".
// #[rule("R-LOAN-3")]
// fn owed(loans: &Rows<Loan>) -> Option<Money> {
//     loans.iter().try_fold(Money::ZERO, |total, (_, loan)| total.checked_add(loan.owed))
// }
//
// // in impl Machine for Application:
// fn needs(_: &Key<LoanApplication>, event: &ApplicationEvent) -> Needs {
//     match event {
//         Apply(application) => Needs::query(open_loans_of(application.customer())),
//         Approve(_) | Withdraw(_) => Needs::nothing(),
//     }
// }
//
// // in decide:
// (Draft(_), Apply(application)) if within_credit_line(&application, owed(input.facts.get(&open_loans_of(application.customer())))) => ...
// ```
//
// The answer is stale the moment it is read: two applications at once both see the old
// loans (D26). That is acceptable for a soft rule like this one; a hard limit needs a
// resource entity, as the daily limit in step 1 does.

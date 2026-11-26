use hk::{Decision, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, Value, ignore, record, reject, rule};
use serde::{Deserialize, Serialize};

pub enum Borrower {}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "u64")]
pub struct Amount(u64);
impl Value for Amount {}

pub struct AmountError;

impl Amount {
    #[rule("R-LOAN-1")]
    pub fn decode(raw: u64) -> Result<Self, AmountError> {
        Ok(Self(raw))
    }

    pub fn zero() -> Self { //~ hk::E4
        Self(0)
    }

    pub(crate) fn none() -> Self {
        Self(0)
    }
}

impl TryFrom<u64> for Amount {
    type Error = AmountError;

    fn try_from(raw: u64) -> Result<Self, AmountError> {
        Self::decode(raw)
    }
}

#[derive(Serialize, Deserialize)]
pub struct Loan(pub(crate) u64);

#[derive(Serialize, Deserialize)]
pub enum LoanEvent {
    Take(Amount),
    Repay(Amount),
    Cancel,
}

pub enum LoanRejection {
    NotAllowed,
}

impl Machine for Loan {
    type Key = Key<Borrower>;
    type Event = LoanEvent;
    type Change = u64;
    type Command = Never;
    type Timer = Never;
    type Rejection = LoanRejection;

    fn fired(timer: Never, _due: Instant) -> LoanEvent {
        match timer {}
    }
}

impl Lifecycle for Loan {
    fn decide_new(input: Input<Self>) -> Decision<Self> { //~ hk::E4
        match input.event {
            // R-LOAN-1: a loan starts with its amount.
            LoanEvent::Take(_) => record(1),
            // R-LOAN-9: invented. //~ hk::E1
            LoanEvent::Repay(_) => ignore(),
            // QUESTION-1: nobody cancels for now.
            LoanEvent::Cancel => reject(LoanRejection::NotAllowed),
        }
    }

    #[rule("R-LOAN-2", "R-LOAN-7", "PROPOSED-7", "R-loan-3")] //~ hk::E1 hk::E2 hk::E1
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match input.event {
            // R-LOAN-2, R-LOAN-1: repaid in full.
            LoanEvent::Repay(_) => record(0),
            LoanEvent::Take(_) | LoanEvent::Cancel => ignore(),
        }
    }

    fn created(change: u64) -> Result<Self, InconsistentLog> {
        Ok(Loan(change))
    }

    fn evolve(self, change: u64) -> Result<Self, InconsistentLog> {
        Ok(Loan(change))
    }
}

/// A calculation without its rule.
pub fn interest(amount: Amount) -> Amount { //~ hk::E4
    amount
}

#[rule("R-LOAN-1")]
pub fn principal(amount: Amount) -> Amount {
    amount
}

/// Doc comments may mention rules (R-LOAN-99) freely.
/// R-LOAN-98: even at the start.
fn private_helper() {}

// Note: plain comments without IDs are not marks.

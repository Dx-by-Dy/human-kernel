//! Decisions: what `decide` returns (D22, D24, D40).
//!
//! A decision either records one change or is a self-loop. A self-loop has three
//! forms: `ignore()`, `reject(reason)` and `no_change()` followed by effects. Effects
//! are commands (`emit`) and timers (`schedule`, `cancel`).
//!
//! A decision may name the rules it follows with `because` (D65). That changes nothing
//! in the step: the rules go into the "why" trace of the simulator and, when it is
//! switched on, of the driver.
//!
//! The builders all return `Decision`, because every arm of a `match` must have one
//! type. So the two malformed shapes, effects after `ignore` or `reject` and
//! `no_change` without effects, compile; `hk-check` reports them, and the driver and
//! the simulator refuse them with `MalformedDecision`.

use alloc::vec::Vec;

use crate::machine::Machine;
use crate::time::Instant;

pub struct Decision<M: Machine> {
    outcome: Outcome<M>,
    effects: Vec<Effect<M>>,
    rules: Vec<&'static str>,
}

pub(crate) enum Outcome<M: Machine> {
    Record(M::Change),
    NoChange,
    Ignore,
    Reject(M::Rejection),
}

pub(crate) enum Effect<M: Machine> {
    Emit(M::Command),
    Schedule(M::Timer, Instant),
    Cancel(M::Timer),
}

/// What a decision did, without its data: the outcome in the "why" trace (D65).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decided {
    Record,
    NoChange,
    Ignore,
    Reject,
}

impl Decided {
    /// The name of the builder: `record`, `no_change`, `ignore` or `reject`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Record => "record",
            Self::NoChange => "no_change",
            Self::Ignore => "ignore",
            Self::Reject => "reject",
        }
    }
}

/// A decision that breaks the form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MalformedDecision {
    /// `ignore()` or `reject(..)` followed by `emit`, `schedule` or `cancel`.
    EffectsAfterSelfLoop,
    /// `no_change()` with no effects: that is `ignore()` without the mark.
    NoChangeWithoutEffects,
}

/// Records a change. Effects may follow.
pub fn record<M: Machine>(change: M::Change) -> Decision<M> {
    Decision::new(Outcome::Record(change))
}

/// Nothing changes, but effects follow. Without effects it is malformed.
pub fn no_change<M: Machine>() -> Decision<M> {
    Decision::new(Outcome::NoChange)
}

/// The event is deliberately ignored. No effects may follow.
pub fn ignore<M: Machine>() -> Decision<M> {
    Decision::new(Outcome::Ignore)
}

/// The event is refused with a reason. No effects may follow.
pub fn reject<M: Machine>(reason: M::Rejection) -> Decision<M> {
    Decision::new(Outcome::Reject(reason))
}

impl<M: Machine> Decision<M> {
    fn new(outcome: Outcome<M>) -> Self {
        Self { outcome, effects: Vec::new(), rules: Vec::new() }
    }

    /// Names a rule this decision follows: `record(..).because("R-ORD-2")` (D65). Call it
    /// once per rule. The step does not depend on it: the rules only go into the "why"
    /// trace, and `hk-check` checks that each one is in the requirements.
    pub fn because(mut self, rule: &'static str) -> Self {
        self.rules.push(rule);
        self
    }

    /// Sends a command. Where it goes is decided by `Dispatch`.
    pub fn emit(mut self, command: M::Command) -> Self {
        self.effects.push(Effect::Emit(command));
        self
    }

    /// Sends one command per item, in order. For a fan-out whose size the decision does
    /// not know in advance, such as one command per child a parent keeps (D52). An empty
    /// list adds nothing, so `no_change().emit_each(nothing)` is malformed.
    pub fn emit_each(mut self, commands: impl IntoIterator<Item = M::Command>) -> Self {
        self.effects.extend(commands.into_iter().map(Effect::Emit));
        self
    }

    /// Schedules a timer of this entity. A timer with the same name is replaced.
    pub fn schedule(mut self, timer: M::Timer, at: Instant) -> Self {
        self.effects.push(Effect::Schedule(timer, at));
        self
    }

    /// Cancels a timer of this entity. Cancelling a timer that is not scheduled does
    /// nothing.
    pub fn cancel(mut self, timer: M::Timer) -> Self {
        self.effects.push(Effect::Cancel(timer));
        self
    }

    /// The outcome, the effects and the rules, if the decision has a valid form.
    pub(crate) fn into_parts(self) -> Result<Parts<M>, MalformedDecision> {
        match (&self.outcome, self.effects.is_empty()) {
            (Outcome::Ignore | Outcome::Reject(_), false) => Err(MalformedDecision::EffectsAfterSelfLoop),
            (Outcome::NoChange, true) => Err(MalformedDecision::NoChangeWithoutEffects),
            (Outcome::Record(_), _) | (Outcome::NoChange, false) | (Outcome::Ignore | Outcome::Reject(_), true) => {
                Ok(Parts { outcome: self.outcome, effects: self.effects, rules: self.rules })
            }
        }
    }
}

/// A decision taken apart by the step.
pub(crate) struct Parts<M: Machine> {
    pub outcome: Outcome<M>,
    pub effects: Vec<Effect<M>>,
    pub rules: Vec<&'static str>,
}

impl<M: Machine> Outcome<M> {
    pub(crate) fn decided(&self) -> Decided {
        match self {
            Self::Record(_) => Decided::Record,
            Self::NoChange => Decided::NoChange,
            Self::Ignore => Decided::Ignore,
            Self::Reject(_) => Decided::Reject,
        }
    }
}

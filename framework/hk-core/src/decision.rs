//! Decisions: what `decide` returns (D22, D24, D40).
//!
//! A decision either records one change or is a self-loop. A self-loop has three
//! forms: `ignore()`, `reject(reason)` and `no_change()` followed by effects. Effects
//! are commands (`emit`) and timers (`schedule`, `cancel`).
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
        Self { outcome, effects: Vec::new() }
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

    /// The outcome and the effects, if the decision has a valid form.
    pub(crate) fn into_parts(self) -> Result<(Outcome<M>, Vec<Effect<M>>), MalformedDecision> {
        match (&self.outcome, self.effects.is_empty()) {
            (Outcome::Ignore | Outcome::Reject(_), false) => Err(MalformedDecision::EffectsAfterSelfLoop),
            (Outcome::NoChange, true) => Err(MalformedDecision::NoChangeWithoutEffects),
            (Outcome::Record(_), _) | (Outcome::NoChange, false) | (Outcome::Ignore | Outcome::Reject(_), true) => {
                Ok((self.outcome, self.effects))
            }
        }
    }
}

//! One step of one entity, as both the simulator and the driver run it (D58).
//!
//! The decision, the application of its change, the check of its form and `Dispatch` of
//! its commands live here, once. The simulator and the driver differ only in what they do
//! with the result: keep it in memory, or store it in one transaction. So the meaning of
//! a step cannot differ between scenarios and production.

use alloc::vec::Vec;

use crate::decision::{Decided, Effect, MalformedDecision, Outcome, Parts};
use crate::dispatch::{Dispatch, Leaving};
use crate::machine::{InconsistentLog, Input, Lifecycle, Machine};
use crate::time::Instant;

/// What a step produced, before anything is stored.
pub struct Stepped<M: Machine> {
    /// The entity after the step: the new state, the old one if nothing changed, or
    /// `None` if it still does not exist.
    pub state: Option<M>,
    /// Whether the decision recorded a change.
    pub changed: bool,
    /// Which builder the decision used, for the "why" trace (D65).
    pub decided: Decided,
    /// The rules the decision named with `because`, in order (D65).
    pub rules: Vec<&'static str>,
    /// The reason, if the decision refused the event. A refusal has no effects.
    pub rejection: Option<M::Rejection>,
    /// Commands after `Dispatch`, in the order the decision emitted them.
    pub outgoing: Vec<Leaving>,
    /// Timers of this entity to schedule or cancel, in order.
    pub timers: Vec<TimerOp<M>>,
}

pub enum TimerOp<M: Machine> {
    /// Replaces a timer with the same name.
    Schedule(M::Timer, Instant),
    /// Does nothing if no such timer is scheduled.
    Cancel(M::Timer),
}

/// A step the driver must not commit: an error of the kernel, not of the event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepError {
    Malformed(MalformedDecision),
    /// `created` or `evolve` refused the recorded change.
    InconsistentLog,
}

/// Runs one step: `decide_new` or `decide`, then `created` or `evolve` for a recorded
/// change, then `Dispatch` for each command.
pub fn step<M: Lifecycle + Dispatch>(current: Option<M>, input: Input<M>) -> Result<Stepped<M>, StepError> {
    let decision = match &current {
        None => M::decide_new(input),
        Some(state) => state.decide(input),
    };
    let Parts { outcome, effects, rules } = decision.into_parts().map_err(StepError::Malformed)?;
    let decided = outcome.decided();

    let (state, changed, rejection) = match outcome {
        Outcome::Record(change) => {
            let applied = match current {
                None => M::created(change),
                Some(state) => state.evolve(change),
            };
            match applied {
                Ok(state) => (Some(state), true, None),
                Err(InconsistentLog) => return Err(StepError::InconsistentLog),
            }
        }
        Outcome::NoChange | Outcome::Ignore => (current, false, None),
        Outcome::Reject(reason) => (current, false, Some(reason)),
    };

    let mut outgoing = Vec::new();
    let mut timers = Vec::new();
    for effect in effects {
        match effect {
            Effect::Emit(command) => outgoing.push(M::dispatch(command).0),
            Effect::Schedule(timer, at) => timers.push(TimerOp::Schedule(timer, at)),
            Effect::Cancel(timer) => timers.push(TimerOp::Cancel(timer)),
        }
    }
    Ok(Stepped { state, changed, decided, rules, outgoing, timers, rejection })
}

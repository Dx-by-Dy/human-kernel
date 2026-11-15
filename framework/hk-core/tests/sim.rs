//! Tests of the simulator itself, on a probe machine that records what happens to it.
//! The kernel rules (no `_`, guards only through `#[guard]`) do not apply here: this is
//! a test of the framework, not a kernel.

use hk_core::testing::{Sim, local};
use hk_core::{
    Decision, Declares, Dispatch, Identity, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Outgoing,
    Payload, Witness, ignore, no_change, record, reject,
};

enum Thing {}

/// What happened to the probe, in order.
struct Probe(Vec<&'static str>);

enum ProbeEvent {
    Create,
    Note(&'static str),
    IgnoreWithEffect,
    NoChangeAlone,
    Refuse,
    Remind(Instant),
    Forget,
    Ping(Key<Thing>),
    AskToRefuse(Key<Thing>),
    Pinged,
    Say(&'static str),
    Fired(Reminder),
}
use ProbeEvent::*;

impl Declares for ProbeEvent {
    type Facts = ();
}

enum ProbeChange {
    Created,
    Noted(&'static str),
}

enum ProbeCommand {
    PingOther(Key<Thing>),
    RefuseOther(Key<Thing>),
    Speak(Words),
}

struct Words(&'static str);
impl Witness for Words {}
impl Payload for Words {}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Reminder {
    Tick,
}
impl Identity for Reminder {}

struct Refused;

impl Machine for Probe {
    type Key = Key<Thing>;
    type Event = ProbeEvent;
    type Change = ProbeChange;
    type Command = ProbeCommand;
    type Timer = Reminder;
    type Rejection = Refused;

    fn fired(timer: Reminder) -> ProbeEvent {
        Fired(timer)
    }
}

impl Lifecycle for Probe {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Create => record(ProbeChange::Created),
            // A probe that does not exist cannot be noted: `created` refuses this change.
            Note(note) => record(ProbeChange::Noted(note)),
            _ => ignore(),
        }
    }

    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match input.event {
            Create => ignore(),
            Note(note) => record(ProbeChange::Noted(note)),
            IgnoreWithEffect => ignore().emit(ProbeCommand::Speak(Words("lost"))),
            NoChangeAlone => no_change(),
            Refuse => reject(Refused),
            Remind(at) => no_change().schedule(Reminder::Tick, at),
            Forget => no_change().cancel(Reminder::Tick),
            Ping(other) => no_change().emit(ProbeCommand::PingOther(other)),
            AskToRefuse(other) => no_change().emit(ProbeCommand::RefuseOther(other)),
            Pinged => record(ProbeChange::Noted("pinged")),
            Say(words) => no_change().emit(ProbeCommand::Speak(Words(words))),
            Fired(Reminder::Tick) => record(ProbeChange::Noted("tick")),
        }
    }

    fn created(change: ProbeChange) -> Result<Self, InconsistentLog> {
        match change {
            ProbeChange::Created => Ok(Probe(Vec::new())),
            ProbeChange::Noted(_) => Err(InconsistentLog),
        }
    }

    fn evolve(mut self, change: ProbeChange) -> Result<Self, InconsistentLog> {
        match change {
            ProbeChange::Created => Err(InconsistentLog),
            ProbeChange::Noted(note) => {
                self.0.push(note);
                Ok(self)
            }
        }
    }
}

impl Dispatch for Probe {
    fn dispatch(command: ProbeCommand) -> Outgoing {
        match command {
            ProbeCommand::PingOther(other) => Outgoing::route::<Probe>(other, Pinged),
            ProbeCommand::RefuseOther(other) => Outgoing::route::<Probe>(other, Refuse),
            ProbeCommand::Speak(words) => Outgoing::execute(words),
        }
    }
}

fn at(time: &str) -> Instant {
    local(time, 0)
}

fn sim_with_probe(time: &str) -> (Sim, Key<Thing>) {
    let mut sim = Sim::starting_at(at(time));
    let probe = sim.new_key::<Thing>();
    sim.accept::<Probe>(probe, Create);
    (sim, probe)
}

fn log(sim: &Sim, probe: Key<Thing>) -> Vec<&'static str> {
    sim.state::<Probe>(probe).map(|probe| probe.0.clone()).unwrap_or_default()
}

// ---- steps ------------------------------------------------------------------------

#[test]
fn an_ignored_first_event_creates_nothing() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let probe = sim.new_key::<Thing>();
    sim.accept::<Probe>(probe, Pinged);
    assert!(sim.state::<Probe>(probe).is_none());
}

#[test]
fn a_rejection_goes_back_and_changes_nothing() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, Note("before"));
    assert!(sim.send::<Probe>(probe, Refuse).is_err());
    assert_eq!(log(&sim, probe), ["before"]);
}

#[test]
#[should_panic(expected = "malformed decision: EffectsAfterSelfLoop")]
fn effects_after_ignore_are_refused() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, IgnoreWithEffect);
}

#[test]
#[should_panic(expected = "malformed decision: NoChangeWithoutEffects")]
fn no_change_without_effects_is_refused() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, NoChangeAlone);
}

#[test]
#[should_panic(expected = "inconsistent log")]
fn a_change_that_does_not_fit_fails() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let probe = sim.new_key::<Thing>();
    sim.accept::<Probe>(probe, Note("before creation"));
}

#[test]
fn executed_payloads_are_kept_in_order() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, Say("one"));
    sim.accept::<Probe>(probe, Say("two"));
    let said: Vec<&str> = sim.executed::<Words>().iter().map(|words| words.0).collect();
    assert_eq!(said, ["one", "two"]);
}

// ---- routes -----------------------------------------------------------------------

#[test]
fn routed_events_wait_for_delivery() {
    let (mut sim, first) = sim_with_probe("2026-01-01 10:00");
    let second = sim.new_key::<Thing>();
    sim.accept::<Probe>(second, Create);

    sim.accept::<Probe>(first, Ping(second));
    assert!(log(&sim, second).is_empty());
    sim.deliver_all();
    assert_eq!(log(&sim, second), ["pinged"]);
}

#[test]
#[should_panic(expected = "a routed event was rejected")]
fn a_rejected_routed_event_fails() {
    let (mut sim, first) = sim_with_probe("2026-01-01 10:00");
    let second = sim.new_key::<Thing>();
    sim.accept::<Probe>(second, Create);
    sim.accept::<Probe>(first, AskToRefuse(second));
    sim.deliver_all();
}

// ---- timers -----------------------------------------------------------------------

#[test]
fn a_timer_fires_at_its_time_and_moves_the_clock_there() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, Remind(at("2026-01-01 10:30")));

    sim.advance_to(at("2026-01-01 10:29"));
    assert!(log(&sim, probe).is_empty());
    sim.advance_to(at("2026-01-01 11:00"));
    assert_eq!(log(&sim, probe), ["tick"]);
    assert_eq!(sim.now(), at("2026-01-01 11:00"));
}

#[test]
fn scheduling_a_timer_again_replaces_it() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, Remind(at("2026-01-01 10:10")));
    sim.accept::<Probe>(probe, Remind(at("2026-01-01 10:20")));

    sim.advance_to(at("2026-01-01 10:15"));
    assert!(log(&sim, probe).is_empty());
    sim.advance_to(at("2026-01-01 12:00"));
    assert_eq!(log(&sim, probe), ["tick"]);
}

#[test]
fn a_cancelled_timer_does_not_fire() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, Remind(at("2026-01-01 10:10")));
    sim.accept::<Probe>(probe, Forget);
    sim.advance_to(at("2026-01-02 10:00"));
    assert!(log(&sim, probe).is_empty());
}

#[test]
fn timers_of_one_entity_are_separate_from_another() {
    let (mut sim, first) = sim_with_probe("2026-01-01 10:00");
    let second = sim.new_key::<Thing>();
    sim.accept::<Probe>(second, Create);
    sim.accept::<Probe>(first, Remind(at("2026-01-01 10:10")));
    sim.accept::<Probe>(second, Remind(at("2026-01-01 10:10")));
    sim.accept::<Probe>(second, Forget);

    sim.advance_to(at("2026-01-01 11:00"));
    assert_eq!(log(&sim, first), ["tick"]);
    assert!(log(&sim, second).is_empty());
}

#[test]
fn a_timer_due_when_a_routed_event_was_produced_fires_before_it_is_delivered() {
    // D43: the receiver's timer is due at the step time of the step that produced the
    // event, so it fires first.
    let (mut sim, receiver) = sim_with_probe("2026-01-01 10:00");
    let sender = sim.new_key::<Thing>();
    sim.accept::<Probe>(sender, Create);

    sim.accept::<Probe>(receiver, Remind(at("2026-01-01 10:00")));
    sim.accept::<Probe>(sender, Ping(receiver));
    sim.deliver_all();
    assert_eq!(log(&sim, receiver), ["tick", "pinged"]);
}

// ---- invariants -------------------------------------------------------------------

fn nobody_was_pinged(sim: &Sim) -> bool {
    sim.all::<Probe>().iter().all(|(_, probe)| !probe.0.contains(&"pinged"))
}

#[test]
fn an_invariant_waits_until_routed_events_are_delivered() {
    let (mut sim, first) = sim_with_probe("2026-01-01 10:00");
    let second = sim.new_key::<Thing>();
    sim.accept::<Probe>(second, Create);
    sim.invariant("nobody is pinged", nobody_was_pinged);
    sim.accept::<Probe>(first, Ping(second)); // not delivered yet: the invariant still holds
}

#[test]
#[should_panic(expected = "invariant failed: nobody is pinged")]
fn a_broken_invariant_fails_the_test() {
    let (mut sim, first) = sim_with_probe("2026-01-01 10:00");
    let second = sim.new_key::<Thing>();
    sim.accept::<Probe>(second, Create);
    sim.invariant("nobody is pinged", nobody_was_pinged);
    sim.accept::<Probe>(first, Ping(second));
    sim.deliver_all();
}

// ---- local time -------------------------------------------------------------------

#[test]
fn local_time_uses_the_offset() {
    assert_eq!(local("2026-11-20 10:00", 3), Instant::from_seconds(1_795_158_000));
    assert_eq!(local("2024-02-29 23:59", 0), Instant::from_seconds(1_709_251_140));
    assert_eq!(local("1970-01-01 00:00", 3), Instant::from_seconds(-10_800));
}

#[test]
#[should_panic(expected = "expected a time like")]
fn a_malformed_local_time_fails() {
    local("2026-13-01 10:00", 3);
}

#[test]
fn keys_and_ids_are_unique() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let first = sim.new_key::<Thing>();
    let second = sim.new_key::<Thing>();
    let id = sim.new_id::<Thing>();
    assert_ne!(first, second);
    assert_ne!(hk_core::__driver::key_to_raw(second), hk_core::__driver::id_to_raw(id));
}

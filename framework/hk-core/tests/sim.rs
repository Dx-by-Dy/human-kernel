//! Tests of the simulator itself, on a probe machine that records what happens to it.
//! The kernel rules (no `_`, guards only through `#[guard]`) do not apply here: this is
//! a test of the framework, not a kernel.

use hk_core::testing::{Cause, Decided, Sim, local};
use hk_core::{
    Decision, Dispatch, Duration, FactQuery, Identity, InconsistentLog, Input, Instant, Key, Lifecycle, Lookup,
    LookupFailed, Machine, Memory, Named, Needs, Never, Outgoing, Payload, Value, Witness, ignore, no_change, record,
    reject,
};
use serde::{Serialize, Serializer};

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
    SayAll(Vec<&'static str>),
    Relay(Key<Thing>, &'static str),
    Claim(Label),
    /// Says the notes of another probe, read as a fact.
    CopyFrom(Key<Thing>),
    /// Asks for the notes of another probe without declaring the query.
    Peek(Key<Thing>),
    /// Declares the notes of the first probe and asks for those of the second.
    Mismatch(Key<Thing>, Key<Thing>),
    RelayCopy(Key<Thing>, Key<Thing>),
    Fired(Reminder, Instant),
}
use ProbeEvent::*;

/// A fact query of the probe: the notes of one probe. `hk-query` is the real
/// implementation; this one keeps the tests of `hk-core` free of it.
struct NotesOf(Key<Thing>);

impl FactQuery for NotesOf {
    type Answer = Vec<&'static str>;

    fn same(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn answer_in(&self, memory: &Memory<'_>) -> Vec<&'static str> {
        memory
            .all::<Probe>()
            .into_iter()
            .find(|(key, _)| *key == self.0)
            .map(|(_, probe)| probe.0.clone())
            .unwrap_or_default()
    }

    /// The simulator never answers from stored rows.
    fn answer_from(&self, _lookup: &mut Lookup<'_>) -> Result<Vec<&'static str>, LookupFailed> {
        Err(LookupFailed)
    }
}

enum ProbeChange {
    Created,
    Noted(&'static str),
}

enum ProbeCommand {
    PingOther(Key<Thing>),
    RefuseOther(Key<Thing>),
    NoteOther(Key<Thing>, &'static str),
    CopyOther(Key<Thing>, Key<Thing>),
    ClaimLabel(Label, Key<Thing>),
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

    fn fired(timer: Reminder, due: Instant) -> ProbeEvent {
        Fired(timer, due)
    }

    fn needs(_key: &Key<Thing>, event: &ProbeEvent) -> Needs {
        match event {
            CopyFrom(other) | Mismatch(other, _) => Needs::query(NotesOf(*other)),
            _ => Needs::nothing(),
        }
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
            Refuse => reject(Refused).because("R-REFUSE-1"),
            Remind(at) => no_change().schedule(Reminder::Tick, at),
            Forget => no_change().cancel(Reminder::Tick),
            Ping(other) => no_change().because("R-PING-1").emit(ProbeCommand::PingOther(other)),
            AskToRefuse(other) => no_change().emit(ProbeCommand::RefuseOther(other)),
            Pinged => record(ProbeChange::Noted("pinged")).because("R-PING-2"),
            Say(words) => no_change().emit(ProbeCommand::Speak(Words(words))),
            SayAll(words) => no_change().emit_each(words.into_iter().map(|words| ProbeCommand::Speak(Words(words)))),
            Relay(other, note) => no_change().emit(ProbeCommand::NoteOther(other, note)),
            Claim(label) => no_change().emit(ProbeCommand::ClaimLabel(label, input.key)),
            CopyFrom(other) | Peek(other) | Mismatch(_, other) => {
                let notes = input.facts.get(&NotesOf(other));
                record(ProbeChange::Noted("copied"))
                    .emit_each(notes.iter().map(|note| ProbeCommand::Speak(Words(note))))
            }
            RelayCopy(to, from) => no_change().emit(ProbeCommand::CopyOther(to, from)),
            // A kernel may compare the due time with the step time (D59, item 8).
            Fired(Reminder::Tick, due) if input.now > due => record(ProbeChange::Noted("late tick")),
            Fired(Reminder::Tick, _) => record(ProbeChange::Noted("tick")),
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
            ProbeCommand::NoteOther(other, note) => Outgoing::route::<Probe>(other, Note(note)),
            ProbeCommand::CopyOther(to, from) => Outgoing::route::<Probe>(to, CopyFrom(from)),
            ProbeCommand::ClaimLabel(label, owner) => Outgoing::route_named::<Holder>(label, HolderEvent::Take(owner)),
            ProbeCommand::Speak(words) => Outgoing::execute(words),
        }
    }
}

// ---- a named probe ------------------------------------------------------------------

/// A label, normalized by its constructor: the name of a `Holder`.
struct Label(String);
impl Value for Label {}

impl Label {
    fn new(raw: &str) -> Self {
        Label(raw.trim().to_lowercase())
    }
}

impl Serialize for Label {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

enum Labels {}

/// Who holds a label. The first `Take` wins, later ones are refused.
struct Holder(Key<Thing>);

enum HolderEvent {
    Take(Key<Thing>),
}

struct Taken;

impl Machine for Holder {
    type Key = Key<Labels>;
    type Event = HolderEvent;
    type Change = Key<Thing>;
    type Command = Never;
    type Timer = Never;
    type Rejection = Taken;

    fn fired(timer: Never, _due: Instant) -> HolderEvent {
        match timer {}
    }
}

impl Named for Holder {
    type Name = Label;
}

impl Lifecycle for Holder {
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            HolderEvent::Take(owner) => record(owner),
        }
    }

    fn decide(&self, _input: Input<Self>) -> Decision<Self> {
        reject(Taken)
    }

    fn created(owner: Key<Thing>) -> Result<Self, InconsistentLog> {
        Ok(Holder(owner))
    }

    fn evolve(self, _owner: Key<Thing>) -> Result<Self, InconsistentLog> {
        Err(InconsistentLog)
    }
}

impl Dispatch for Holder {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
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
fn the_trace_says_why_each_step_was_taken() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    let other = sim.new_key::<Thing>();
    sim.accept::<Probe>(other, Create);
    sim.accept::<Probe>(probe, Ping(other));
    sim.deliver_all();
    assert!(sim.send::<Probe>(probe, Refuse).is_err());

    let steps: Vec<_> =
        sim.trace().iter().map(|step| (step.cause, step.decided, step.rules.clone(), step.commands.clone())).collect();
    assert_eq!(
        steps,
        [
            (Cause::Sent, Decided::Record, vec![], vec![]),
            (Cause::Sent, Decided::Record, vec![], vec![]),
            (Cause::Sent, Decided::NoChange, vec!["R-PING-1"], vec!["Probe"]),
            (Cause::Routed, Decided::Record, vec!["R-PING-2"], vec![]),
            (Cause::Sent, Decided::Reject, vec!["R-REFUSE-1"], vec![]),
        ]
    );
    let line = sim.trace()[2].to_string();
    assert!(line.starts_with("2026-01-01 10:00 Probe "), "{line}");
    assert!(line.ends_with(" sent: no_change because R-PING-1 -> Probe"), "{line}");
}

#[test]
fn the_trace_can_be_switched_off() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.trace_off();
    sim.accept::<Probe>(probe, Note("after"));
    assert!(sim.trace().is_empty());
    assert_eq!(sim.render_trace(), "");
}

#[test]
#[should_panic(expected = "routed: reject because R-REFUSE-1")]
fn a_failure_ends_with_the_last_steps_of_the_trace() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    let other = sim.new_key::<Thing>();
    sim.accept::<Probe>(other, Create);
    sim.accept::<Probe>(probe, AskToRefuse(other));
    sim.deliver_all();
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

#[test]
fn a_delayed_timer_fires_late_and_carries_its_due_time() {
    // D59, item 8: the step time is when the timer fired, the event has its due time.
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.delay_timers(Duration::seconds(5 * 60));
    sim.accept::<Probe>(probe, Remind(at("2026-01-01 10:30")));

    sim.advance_to(at("2026-01-01 10:34"));
    assert!(log(&sim, probe).is_empty());
    sim.advance_to(at("2026-01-01 10:35"));
    assert_eq!(log(&sim, probe), ["late tick"]);
}

#[test]
fn a_delayed_timer_still_fires_before_a_routed_event_produced_after_its_due_time() {
    // D43 holds when the timer is late: the routed event waits for it.
    let (mut sim, receiver) = sim_with_probe("2026-01-01 10:00");
    let sender = sim.new_key::<Thing>();
    sim.accept::<Probe>(sender, Create);
    sim.delay_timers(Duration::hours(1));
    sim.accept::<Probe>(receiver, Remind(at("2026-01-01 10:10")));

    sim.advance_to(at("2026-01-01 10:30"));
    assert!(log(&sim, receiver).is_empty());
    sim.accept::<Probe>(sender, Ping(receiver));
    sim.deliver_all();
    assert_eq!(log(&sim, receiver), ["late tick", "pinged"]);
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

#[test]
fn keys_are_not_issued_in_key_order() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let issued: Vec<u128> = (0..8).map(|_| hk_core::__driver::key_to_raw(sim.new_key::<Thing>())).collect();
    let mut sorted = issued.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), issued.len(), "keys are unique");
    assert_ne!(sorted, issued, "key order is not issue order");
}

#[test]
fn keys_are_the_same_in_every_run() {
    let mut one = Sim::starting_at(at("2026-01-01 10:00"));
    let mut other = Sim::starting_at(at("2026-06-01 10:00"));
    assert_eq!(one.new_key::<Thing>(), other.new_key::<Thing>());
}

// ---- decisions with many commands ---------------------------------------------------

#[test]
fn emit_each_sends_one_command_per_item_in_order() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, SayAll(vec!["one", "two", "three"]));
    let said: Vec<&str> = sim.executed::<Words>().iter().map(|words| words.0).collect();
    assert_eq!(said, ["one", "two", "three"]);
}

#[test]
#[should_panic(expected = "NoChangeWithoutEffects")]
fn emit_each_of_nothing_after_no_change_is_refused() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    let _ = sim.send::<Probe>(probe, SayAll(Vec::new()));
}

#[test]
fn routes_from_one_entity_to_another_keep_the_order_of_their_steps() {
    let (mut sim, from) = sim_with_probe("2026-01-01 10:00");
    let to = sim.new_key::<Thing>();
    sim.accept::<Probe>(to, Create);
    sim.accept::<Probe>(from, Relay(to, "first"));
    sim.accept::<Probe>(from, Relay(to, "second"));
    sim.deliver_all();
    assert_eq!(log(&sim, to), ["first", "second"]);
}

// ---- named entities ---------------------------------------------------------------

#[test]
fn events_for_one_name_reach_one_entity() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let first = sim.new_key::<Thing>();
    let second = sim.new_key::<Thing>();
    assert!(sim.send_named::<Holder>(Label::new("blue"), HolderEvent::Take(first)).is_ok());
    assert!(sim.send_named::<Holder>(Label::new("blue"), HolderEvent::Take(second)).is_err());
    assert!(sim.send_named::<Holder>(Label::new("green"), HolderEvent::Take(second)).is_ok());
    assert_eq!(sim.state_named::<Holder>(&Label::new("blue")).map(|holder| holder.0), Some(first));
}

#[test]
fn names_are_the_same_when_they_serialize_the_same() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let owner = sim.new_key::<Thing>();
    sim.accept_named::<Holder>(Label::new(" Blue "), HolderEvent::Take(owner));
    assert!(sim.state_named::<Holder>(&Label::new("blue")).is_some());
}

#[test]
fn a_name_never_seen_has_no_entity() {
    let sim = Sim::starting_at(at("2026-01-01 10:00"));
    assert!(sim.state_named::<Holder>(&Label::new("blue")).is_none());
}

#[test]
fn a_route_to_a_name_is_delivered_as_a_step_of_its_own() {
    let (mut sim, probe) = sim_with_probe("2026-01-01 10:00");
    sim.accept::<Probe>(probe, Claim(Label::new("blue")));
    assert!(sim.state_named::<Holder>(&Label::new("blue")).is_none());
    sim.deliver_all();
    assert_eq!(sim.state_named::<Holder>(&Label::new("blue")).map(|holder| holder.0), Some(probe));
}

// ---- facts ------------------------------------------------------------------------

fn noted(sim: &mut Sim, notes: &[&'static str]) -> Key<Thing> {
    let probe = sim.new_key::<Thing>();
    sim.accept::<Probe>(probe, Create);
    for note in notes {
        sim.accept::<Probe>(probe, Note(note));
    }
    probe
}

fn said(sim: &Sim) -> Vec<&'static str> {
    sim.executed::<Words>().iter().map(|words| words.0).collect()
}

#[test]
fn a_declared_fact_is_answered_before_the_step() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let source = noted(&mut sim, &["x", "y"]);
    let reader = noted(&mut sim, &[]);
    sim.accept::<Probe>(reader, CopyFrom(source));
    assert_eq!(said(&sim), ["x", "y"]);
}

#[test]
fn a_fact_is_the_state_before_the_step() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let probe = noted(&mut sim, &["x"]);
    // The probe reads its own notes; the note this step records is not in the fact.
    sim.accept::<Probe>(probe, CopyFrom(probe));
    assert_eq!(said(&sim), ["x"]);
    assert_eq!(log(&sim, probe), ["x", "copied"]);
}

#[test]
fn a_routed_event_gets_its_facts_too() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let source = noted(&mut sim, &["x"]);
    let reader = noted(&mut sim, &[]);
    let sender = noted(&mut sim, &[]);
    sim.accept::<Probe>(sender, RelayCopy(reader, source));
    sim.deliver_all();
    assert_eq!(said(&sim), ["x"]);
}

#[test]
#[should_panic(expected = "did not declare")]
fn asking_for_an_undeclared_query_fails() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let source = noted(&mut sim, &["x"]);
    let reader = noted(&mut sim, &[]);
    let _ = sim.send::<Probe>(reader, Peek(source));
}

#[test]
#[should_panic(expected = "did not declare")]
fn a_query_with_another_value_is_not_the_declared_one() {
    let mut sim = Sim::starting_at(at("2026-01-01 10:00"));
    let declared = noted(&mut sim, &["x"]);
    let asked = noted(&mut sim, &["y"]);
    let reader = noted(&mut sim, &[]);
    let _ = sim.send::<Probe>(reader, Mismatch(declared, asked));
}

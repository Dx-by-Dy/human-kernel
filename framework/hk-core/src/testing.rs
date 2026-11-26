//! The simulator: a deterministic driver in memory for business scenarios (D37).
//!
//! It runs each step with the same function as the driver (`step`, D58): decision,
//! application, effects. Entities of
//! all machines, the names of named entities, the outbox with routed events, timers and
//! the clock live in one `Sim`. There is no storage, no concurrency and no real clock:
//! the test moves time.
//!
//! Keys, IDs and event UIDs are issued in a pseudo-random order with a fixed seed
//! (D49): unique and the same in every run, but key order is not issue order. So a
//! kernel that takes key order for creation order fails its scenarios.
//!
//! The simulator keeps the "why" trace of every step (D65): which machine decided, on
//! what, with which builder and rules, and where its commands went. `trace_off` stops
//! it. When the simulator fails a test, the message ends with the last steps of the
//! trace.
//!
//! A scenario fails by panicking, like any Rust test. The simulator panics on what the
//! driver would refuse to commit: a malformed decision, an inconsistent log, a failed
//! invariant, a routed event or a timer that a machine rejects.

// Panicking is how the simulator fails a test.
#![allow(clippy::panic)]

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::{Any, TypeId};
use core::fmt;

use serde::Serialize;

pub use crate::decision::Decided;
use crate::dispatch::{Dispatch, Leaving, Payload, Routed, short_type_name};
use crate::facts::{FactQuery, Memory};
use crate::ids::sealed::FromRaw;
use crate::ids::{EventUid, Id, Key};
use crate::machine::{Input, Lifecycle, Machine, Named};
use crate::step::{StepError, TimerOp, step};
use crate::time::{Duration, Instant};

/// A named check over all states of the simulator (D41).
type Invariant = (&'static str, fn(&Sim) -> bool);

/// How many steps of the trace a failure message shows.
const TRACE_TAIL: usize = 10;

/// One step in the "why" trace (D65).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Traced {
    /// The step time.
    pub at: Instant,
    /// The type name of the machine that decided.
    pub machine: &'static str,
    /// The key of the entity, shortened for reading: the first eight hex digits.
    pub key: String,
    /// What the event was: sent by the shell, routed, or a timer firing.
    pub cause: Cause,
    pub decided: Decided,
    /// The rules the decision named with `because`.
    pub rules: Vec<&'static str>,
    /// Where each command went, in order: the receiving machine of a route or the
    /// payload type of a command for an executor.
    pub commands: Vec<&'static str>,
    /// How many timers the step scheduled and cancelled.
    pub scheduled: usize,
    pub cancelled: usize,
}

/// Where the event of a step came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cause {
    Sent,
    Routed,
    Timer,
}

impl fmt::Display for Traced {
    /// `2026-11-20 07:00 Order 1a2b3c4d sent: record because R-ORD-2 -> Shipment, Stock; schedule 1`,
    /// the time in UTC.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cause = match self.cause {
            Cause::Sent => "sent",
            Cause::Routed => "routed",
            Cause::Timer => "timer",
        };
        write!(f, "{} {} {} {cause}: {}", utc(self.at), self.machine, self.key, self.decided.as_str())?;
        if !self.rules.is_empty() {
            write!(f, " because {}", self.rules.join(", "))?;
        }
        if !self.commands.is_empty() {
            write!(f, " -> {}", self.commands.join(", "))?;
        }
        if self.scheduled > 0 {
            write!(f, "; schedule {}", self.scheduled)?;
        }
        if self.cancelled > 0 {
            write!(f, "; cancel {}", self.cancelled)?;
        }
        Ok(())
    }
}

pub struct Sim {
    now: Instant,
    /// How many keys, IDs and event UIDs were issued. Each gets a distinct raw number,
    /// a permutation of this count (`scramble`).
    issued: u128,
    /// The key of each name of a named entity, per machine type (D51).
    names: BTreeMap<(TypeId, Vec<u8>), u128>,
    /// Source of the order of timers scheduled for the same instant.
    last_timer_order: u128,
    /// How late each timer fires after its due time (D59, item 8).
    timer_delay: Duration,
    /// One table per machine type: `BTreeMap<M::Key, M>`.
    tables: BTreeMap<TypeId, Box<dyn Any>>,
    outbox: VecDeque<RoutedEvent>,
    timers: Vec<ScheduledTimer>,
    /// Data handed to shell executors, in order.
    executed: Vec<Box<dyn Any>>,
    invariants: Vec<Invariant>,
    /// The "why" trace, while it is on (D65).
    trace: Option<Vec<Traced>>,
}

struct RoutedEvent {
    /// The step time of the step that produced the event (D43).
    produced_at: Instant,
    routed: Box<dyn Routed>,
}

struct ScheduledTimer {
    due: Instant,
    order: u128,
    timer: Box<dyn PendingTimer>,
}

/// A scheduled timer with the machine type erased.
trait PendingTimer {
    fn fire(self: Box<Self>, sim: &mut Sim, due: Instant);
    fn as_any(&self) -> &dyn Any;
}

struct TimerOf<M: Machine> {
    key: M::Key,
    timer: M::Timer,
}

impl<M> PendingTimer for TimerOf<M>
where
    M: Lifecycle + Dispatch,
{
    fn fire(self: Box<Self>, sim: &mut Sim, due: Instant) {
        sim.step_without_sender::<M>(self.key, M::fired(self.timer, due), Cause::Timer, "a timer firing");
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Sim {
    pub fn starting_at(now: Instant) -> Self {
        Self {
            now,
            issued: 0,
            names: BTreeMap::new(),
            last_timer_order: 0,
            timer_delay: Duration::seconds(0),
            tables: BTreeMap::new(),
            outbox: VecDeque::new(),
            timers: Vec::new(),
            executed: Vec::new(),
            invariants: Vec::new(),
            trace: Some(Vec::new()),
        }
    }

    pub fn now(&self) -> Instant {
        self.now
    }

    /// A key no other entity has.
    pub fn new_key<T>(&mut self) -> Key<T> {
        Key::from_raw(self.next_raw())
    }

    /// An ID nothing else has.
    pub fn new_id<T>(&mut self) -> Id<T> {
        Id::from_raw(self.next_raw())
    }

    /// Runs one step for an event the shell sends directly, at the current time.
    /// Routed events it produces stay in the outbox until `deliver_all`.
    pub fn send<M>(&mut self, to: M::Key, event: M::Event) -> Result<(), M::Rejection>
    where
        M: Lifecycle + Dispatch,
    {
        let result = self.step::<M>(to, event, Cause::Sent);
        if self.outbox.is_empty() {
            self.check_invariants();
        }
        result
    }

    /// Like `send`, and fails the test if the event is rejected.
    pub fn accept<M>(&mut self, to: M::Key, event: M::Event)
    where
        M: Lifecycle + Dispatch,
    {
        if self.send::<M>(to, event).is_err() {
            self.fail("the event was rejected");
        }
    }

    /// `send` for the named entity with this name (D51).
    pub fn send_named<M>(&mut self, name: M::Name, event: M::Event) -> Result<(), M::Rejection>
    where
        M: Named + Lifecycle + Dispatch,
    {
        let key = self.key_of_name::<M>(&name);
        self.send::<M>(key, event)
    }

    /// `accept` for the named entity with this name.
    pub fn accept_named<M>(&mut self, name: M::Name, event: M::Event)
    where
        M: Named + Lifecycle + Dispatch,
    {
        if self.send_named::<M>(name, event).is_err() {
            self.fail("the event was rejected");
        }
    }

    /// Delivers routed events until none are left, including those that deliveries
    /// produce. Before each delivery, timers due at or before the step time that
    /// produced the event fire first (D43).
    pub fn deliver_all(&mut self) {
        while let Some(next) = self.outbox.pop_front() {
            self.fire_timers_due(next.produced_at);
            next.routed.deliver(self);
        }
        self.check_invariants();
    }

    /// Moves the clock to `at`. Due timers fire in order of their time, each at its own
    /// time plus the timer delay, and what they produce is delivered before the next one
    /// fires. A timer whose due time plus the delay is after `at` has not fired yet.
    pub fn advance_to(&mut self, at: Instant) {
        while let Some(next) = self.take_next_timer(self.latest_due_by(at)) {
            let fires_at = next.due.saturating_add(self.timer_delay);
            if fires_at > self.now {
                self.now = fires_at;
            }
            next.timer.fire(self, next.due);
            self.deliver_all();
        }
        if at > self.now {
            self.now = at;
        }
        self.check_invariants();
    }

    /// From now on each timer fires `delay` after its due time, as when the driver is
    /// late: the step time of the firing is later than the due time the event carries
    /// (D59, item 8). Zero by default. A routed event still waits for the receiver's
    /// timers due by the time it was produced (D43), late or not.
    pub fn delay_timers(&mut self, delay: Duration) {
        assert!(delay.as_seconds() >= 0, "a timer cannot fire before it is due");
        self.timer_delay = delay;
    }

    /// The state of one entity, if it exists.
    pub fn state<M: Lifecycle>(&self, key: M::Key) -> Option<&M> {
        self.table::<M>().and_then(|table| table.get(&key))
    }

    /// The state of the named entity with this name, if it exists.
    pub fn state_named<M: Named + Lifecycle>(&self, name: &M::Name) -> Option<&M> {
        let raw = self.names.get(&(TypeId::of::<M>(), Self::bytes_of(name)))?;
        self.state::<M>(M::Key::from_raw(*raw))
    }

    /// All entities of one machine, in key order.
    pub fn all<M: Lifecycle>(&self) -> Vec<(M::Key, &M)> {
        Memory::new(&self.tables).all::<M>()
    }

    /// The reference answer to a query over the current states (D16): what a contract
    /// gets in a scenario. Facts of a step are answered the same way.
    pub fn answer<Q: FactQuery>(&self, query: Q) -> Q::Answer {
        query.answer_in(&Memory::new(&self.tables))
    }

    /// Data handed to shell executors of this payload type so far, in order.
    pub fn executed<P: Payload>(&self) -> Vec<&P> {
        self.executed.iter().filter_map(|payload| payload.downcast_ref::<P>()).collect()
    }

    /// A check over all states (D41). It runs whenever no routed events are left in the
    /// outbox; a failure fails the test with `name`.
    pub fn invariant(&mut self, name: &'static str, holds: fn(&Sim) -> bool) {
        self.invariants.push((name, holds));
        self.check_invariants();
    }

    /// The "why" trace so far (D65): one entry per step, in order. Empty after
    /// `trace_off`.
    pub fn trace(&self) -> &[Traced] {
        self.trace.as_deref().unwrap_or_default()
    }

    /// Stops keeping the trace and drops what was kept, for long scenarios where it is
    /// not wanted.
    pub fn trace_off(&mut self) {
        self.trace = None;
    }

    /// The trace as text, one step per line.
    pub fn render_trace(&self) -> String {
        self.trace().iter().map(|step| format!("{step}\n")).collect()
    }

    // ---- steps ----------------------------------------------------------------------

    pub(crate) fn deliver_routed<M>(&mut self, to: M::Key, event: M::Event)
    where
        M: Lifecycle + Dispatch,
    {
        self.step_without_sender::<M>(to, event, Cause::Routed, "a routed event");
    }

    pub(crate) fn deliver_named<M>(&mut self, to: M::Name, event: M::Event)
    where
        M: Named + Lifecycle + Dispatch,
    {
        let key = self.key_of_name::<M>(&to);
        self.step_without_sender::<M>(key, event, Cause::Routed, "a routed event");
    }

    /// The key of a name; the first time a name is seen, a new key (D51).
    fn key_of_name<M: Named>(&mut self, name: &M::Name) -> M::Key {
        let name = (TypeId::of::<M>(), Self::bytes_of(name));
        let raw = match self.names.get(&name) {
            Some(raw) => *raw,
            None => {
                let raw = self.next_raw();
                self.names.insert(name, raw);
                raw
            }
        };
        M::Key::from_raw(raw)
    }

    /// The bytes that identify a name (D51): its `postcard` form (D57).
    fn bytes_of<N: Serialize>(name: &N) -> Vec<u8> {
        match postcard::to_allocvec(name) {
            Ok(bytes) => bytes,
            Err(error) => panic!("a name failed to serialize: {error}"),
        }
    }

    /// A step for an event that nobody waits for an answer to. A rejection would go
    /// nowhere, so the simulator treats it as an error of the kernel.
    fn step_without_sender<M>(&mut self, to: M::Key, event: M::Event, cause: Cause, what: &str)
    where
        M: Lifecycle + Dispatch,
    {
        if self.step::<M>(to, event, cause).is_err() {
            self.fail(&format!("{what} was rejected, but it has no sender to get the rejection"));
        }
    }

    fn step<M>(&mut self, key: M::Key, event: M::Event, cause: Cause) -> Result<(), M::Rejection>
    where
        M: Lifecycle + Dispatch,
    {
        // Facts are answered before the step, over the states as they are now (D31).
        let facts = M::needs(&key, &event).answer_in(&Memory::new(&self.tables));
        let input = Input { uid: EventUid::from_raw(self.next_raw()), key, event, facts, now: self.now };
        let current = self.table_mut::<M>().remove(&key);
        let stepped = match step(current, input) {
            Ok(stepped) => stepped,
            Err(StepError::Malformed(malformed)) => self.fail(&format!("malformed decision: {malformed:?}")),
            Err(StepError::InconsistentLog) => {
                self.fail("inconsistent log: the recorded change does not fit the state")
            }
        };
        if let Some(trace) = &mut self.trace {
            let commands = stepped
                .outgoing
                .iter()
                .map(|leaving| match leaving {
                    Leaving::Route(route) => route.machine_name(),
                    Leaving::Execute(_, kind) => kind,
                })
                .collect();
            let scheduled = stepped.timers.iter().filter(|op| matches!(op, TimerOp::Schedule(..))).count();
            trace.push(Traced {
                at: self.now,
                machine: short_type_name::<M>(),
                key: short_key(key.to_raw()),
                cause,
                decided: stepped.decided,
                rules: stepped.rules.clone(),
                commands,
                scheduled,
                cancelled: stepped.timers.len().saturating_sub(scheduled),
            });
        }
        if let Some(state) = stepped.state {
            self.table_mut::<M>().insert(key, state);
        }
        for leaving in stepped.outgoing {
            match leaving {
                Leaving::Route(route) => self.outbox.push_back(RoutedEvent { produced_at: self.now, routed: route.0 }),
                Leaving::Execute(payload, _) => self.executed.push(payload),
            }
        }
        for timer in stepped.timers {
            match timer {
                TimerOp::Schedule(timer, at) => self.schedule::<M>(key, timer, at),
                TimerOp::Cancel(timer) => self.cancel::<M>(key, timer),
            }
        }
        match stepped.rejection {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }

    // ---- timers ---------------------------------------------------------------------

    fn schedule<M>(&mut self, key: M::Key, timer: M::Timer, due: Instant)
    where
        M: Lifecycle + Dispatch,
    {
        self.cancel::<M>(key, timer);
        self.last_timer_order = self.last_timer_order.saturating_add(1);
        let order = self.last_timer_order;
        self.timers.push(ScheduledTimer { due, order, timer: Box::new(TimerOf::<M> { key, timer }) });
    }

    fn cancel<M: Machine>(&mut self, key: M::Key, timer: M::Timer) {
        self.timers.retain(|scheduled| {
            let same = scheduled.timer.as_any().downcast_ref::<TimerOf<M>>();
            !same.is_some_and(|same| same.key == key && same.timer == timer)
        });
    }

    fn fire_timers_due(&mut self, up_to: Instant) {
        while let Some(next) = self.take_next_timer(up_to) {
            next.timer.fire(self, next.due);
        }
    }

    /// The latest due time of a timer that has fired by `at`, given the timer delay.
    fn latest_due_by(&self, at: Instant) -> Instant {
        Instant::from_seconds(at.seconds().saturating_sub(self.timer_delay.as_seconds()))
    }

    /// The earliest timer due at or before `up_to`; of two at the same time, the one
    /// scheduled first.
    fn take_next_timer(&mut self, up_to: Instant) -> Option<ScheduledTimer> {
        let position = self
            .timers
            .iter()
            .enumerate()
            .filter(|(_, scheduled)| scheduled.due <= up_to)
            .min_by_key(|(_, scheduled)| (scheduled.due, scheduled.order))
            .map(|(position, _)| position)?;
        Some(self.timers.swap_remove(position))
    }

    // ---- tables and checks ----------------------------------------------------------

    fn next_raw(&mut self) -> u128 {
        self.issued = self.issued.saturating_add(1);
        scramble(self.issued)
    }

    fn table<M: Machine>(&self) -> Option<&BTreeMap<M::Key, M>> {
        self.tables.get(&TypeId::of::<M>()).and_then(|table| table.downcast_ref())
    }

    fn table_mut<M: Machine>(&mut self) -> &mut BTreeMap<M::Key, M> {
        let table = self.tables.entry(TypeId::of::<M>()).or_insert_with(|| Box::new(BTreeMap::<M::Key, M>::new()));
        match table.downcast_mut() {
            Some(table) => table,
            None => panic!("the table of a machine has another type: tables are keyed by type"),
        }
    }

    fn check_invariants(&self) {
        for (name, holds) in &self.invariants {
            if !holds(self) {
                self.fail(&format!("invariant failed: {name}"));
            }
        }
    }

    /// Fails the test with the message and the last steps of the trace.
    fn fail(&self, message: &str) -> ! {
        let trace = self.trace();
        if trace.is_empty() {
            panic!("{message}");
        }
        let tail: String =
            trace.iter().skip(trace.len().saturating_sub(TRACE_TAIL)).map(|step| format!("\n  {step}")).collect();
        panic!("{message}\nlast steps:{tail}");
    }
}

/// The first eight hex digits of a raw key: enough to tell entities apart when reading.
fn short_key(raw: u128) -> String {
    format!("{:08x}", raw >> 96)
}

/// A fixed permutation of `u128` (D49): distinct counts give distinct numbers, in an
/// order unrelated to the count. Each step is a bijection: xor with a constant, an
/// xor-shift, and a multiplication by an odd constant modulo 2^128.
fn scramble(count: u128) -> u128 {
    const SEED: u128 = 0x6a09_e667_f3bc_c908_b2fb_1366_ea95_7d3e;
    const ODD_1: u128 = 0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835;
    const ODD_2: u128 = 0xbf58_476d_1ce4_e5b9_94d0_49bb_1331_11eb;
    let mut x = count ^ SEED;
    x ^= x >> 67;
    x = x.wrapping_mul(ODD_1);
    x ^= x >> 59;
    x = x.wrapping_mul(ODD_2);
    x ^ (x >> 64)
}

/// An instant from a local time with a fixed offset: `local("2026-11-20 10:00", 3)` is
/// 10:00 at UTC+03:00. Fails the test on a malformed time.
pub fn local(time: &str, offset_hours: i64) -> Instant {
    match parse_local_seconds(time) {
        Some(seconds) => Instant::from_seconds(seconds.saturating_sub(offset_hours.saturating_mul(3600))),
        None => panic!("expected a time like \"2026-11-20 10:00\", got {time:?}"),
    }
}

// Calendar numbers from a test literal are small, so plain arithmetic cannot overflow.
#[allow(clippy::arithmetic_side_effects)]
fn parse_local_seconds(time: &str) -> Option<i64> {
    let (date, clock) = time.split_once(' ')?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let (hour, minute) = clock.split_once(':')?;
    let hour: i64 = hour.parse().ok()?;
    let minute: i64 = minute.parse().ok()?;
    let valid = parts.next().is_none()
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..=23).contains(&hour)
        && (0..=59).contains(&minute);
    valid.then(|| days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60)
}

/// An instant as `2026-11-20 07:00` in UTC, for the trace.
#[allow(clippy::arithmetic_side_effects)]
fn utc(at: Instant) -> String {
    let seconds = at.seconds();
    let (days, of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", of_day / 3600, of_day % 3600 / 60)
}

/// The date of a day counted from 1970-01-01 (Howard Hinnant's `civil_from_days`).
#[allow(clippy::arithmetic_side_effects)]
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 { month_from_march + 3 } else { month_from_march - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar
/// (Howard Hinnant's `days_from_civil`).
#[allow(clippy::arithmetic_side_effects)]
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

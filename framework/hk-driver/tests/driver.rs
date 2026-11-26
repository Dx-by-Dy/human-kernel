//! Tests of the driver on the probe machines of `probe/mod.rs`.

mod probe;

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use hk_core::Key;
use hk_core::testing::Sim;
use hk_driver::{Decided, Driver, DriverError, KernelError, ManualClock, Sent};
use hk_query::Query;
use probe::*;

fn database(test: &str) -> PathBuf {
    database_in(&std::env::temp_dir(), test)
}

fn fresh(test: &str) -> (Driver, ManualClock, Heard, PathBuf) {
    fresh_in(&std::env::temp_dir(), test)
}

// ---- steps --------------------------------------------------------------------------------

#[test]
fn a_committed_step_survives_a_restart() {
    let (driver, clock, heard, path) = fresh("restart");
    let probe = driver.new_key();
    assert!(matches!(send(&driver, probe, Note("one".into())), Sent::Done));
    drop(driver);
    let driver = start(&path, &clock, &heard);
    assert_eq!(notes(&driver, probe), ["one"]);
}

#[test]
fn an_event_with_a_known_uid_is_dropped() {
    let (driver, ..) = fresh("duplicate");
    let probe = driver.new_key();
    let uid = driver.uid_of("webhook", "evt_1");
    assert!(matches!(driver.send::<Probe>(uid, probe, Note("one".into())).unwrap(), Sent::Done));
    assert!(matches!(driver.send::<Probe>(uid, probe, Note("one".into())).unwrap(), Sent::Duplicate));
    assert_eq!(notes(&driver, probe), ["one"]);

    let refused = driver.uid_of("webhook", "evt_2");
    assert!(matches!(driver.send::<Probe>(refused, probe, Refuse).unwrap(), Sent::Rejected(Refused)));
    assert!(matches!(driver.send::<Probe>(refused, probe, Refuse).unwrap(), Sent::Duplicate));
}

#[test]
fn the_trace_is_off_by_default() {
    let (driver, ..) = fresh("trace-off");
    let probe = driver.new_key();
    send(&driver, probe, Note("one".into()));
    assert!(driver.trace_of::<Probe>(probe).unwrap().is_empty());
}

#[test]
fn with_trace_each_step_says_why() {
    let path = database("trace-on");
    let clock = ManualClock::starting_at(at(0));
    let heard = Heard::default();
    let driver = builder(&path, &clock, &heard).trace().start().unwrap();
    let (probe, other) = (driver.new_key(), driver.new_key());
    send(&driver, probe, Note("one".into()));
    send(&driver, probe, Relay(other, "two".into()));
    assert!(matches!(send(&driver, probe, Refuse), Sent::Rejected(Refused)));
    driver.run_until_idle().unwrap();

    let why = |key| -> Vec<(Decided, Vec<String>, Vec<String>)> {
        driver
            .trace_of::<Probe>(key)
            .unwrap()
            .into_iter()
            .map(|step| (step.decided, step.rules, step.commands))
            .collect()
    };
    let strings = |items: &[&str]| -> Vec<String> { items.iter().map(|item| item.to_string()).collect() };
    assert_eq!(
        why(probe),
        [
            (Decided::Record, strings(&["R-NOTE-1"]), vec![]),
            (Decided::NoChange, strings(&["R-RELAY-1", "R-NOTE-1"]), strings(&["probe"])),
            (Decided::Reject, strings(&["R-REFUSE-1"]), vec![]),
        ]
    );
    // The routed event is a step of the receiver, traced under its own key.
    assert_eq!(why(other), [(Decided::Record, strings(&["R-NOTE-1"]), vec![])]);
}

#[test]
fn uids_from_external_ids_are_stable_and_distinct() {
    let (driver, ..) = fresh("uids");
    assert_eq!(driver.uid_of("webhook", "evt_1"), driver.uid_of("webhook", "evt_1"));
    assert_ne!(driver.uid_of("webhook", "evt_1"), driver.uid_of("webhook", "evt_2"));
    assert_ne!(driver.uid_of("ab", "c"), driver.uid_of("a", "bc"));
    assert_ne!(driver.new_uid(), driver.new_uid());
}

#[test]
fn a_rejection_goes_back_and_changes_nothing() {
    let (driver, ..) = fresh("rejection");
    let probe = driver.new_key();
    send(&driver, probe, Note("one".into()));
    assert!(matches!(send(&driver, probe, Refuse), Sent::Rejected(Refused)));
    assert_eq!(notes(&driver, probe), ["one"]);
}

#[test]
fn kernel_errors_commit_nothing() {
    let (driver, ..) = fresh("kernel-errors");
    let probe = driver.new_key();
    send(&driver, probe, Note("one".into()));
    let uid = driver.new_uid();
    let panicked = driver.send::<Probe>(uid, probe, Panic);
    assert!(
        matches!(panicked, Err(DriverError::Kernel(KernelError::Panicked(message))) if message == "the probe panics")
    );
    let malformed = driver.send::<Probe>(driver.new_uid(), probe, Malformed);
    assert!(matches!(malformed, Err(DriverError::Kernel(KernelError::Malformed(_)))));
    assert_eq!(notes(&driver, probe), ["one"]);
    // The failed event was not recorded, so it can be sent again once the kernel is fixed.
    assert!(matches!(driver.send::<Probe>(uid, probe, Note("two".into())).unwrap(), Sent::Done));
    driver.run_until_idle().unwrap();
    assert_eq!(notes(&driver, probe), ["one", "two"]);
}

#[test]
fn a_fact_not_declared_is_a_kernel_error() {
    let (driver, ..) = fresh("undeclared-fact");
    let probe = driver.new_key();
    let peeked = driver.send::<Probe>(driver.new_uid(), probe, Peek(driver.new_key()));
    assert!(matches!(peeked, Err(DriverError::Kernel(KernelError::Panicked(_)))));
    assert!(driver.state::<Probe>(probe).unwrap().is_none());
}

#[test]
fn steps_of_one_entity_run_one_at_a_time() {
    let (driver, ..) = fresh("concurrency");
    let driver = Arc::new(driver);
    let stock = driver.new_key();
    driver.send::<Stock>(driver.new_uid(), stock, StockEvent::Fill(3)).unwrap();
    let takers: Vec<_> = (0..8)
        .map(|_| {
            let driver = driver.clone();
            thread::spawn(move || {
                matches!(driver.send::<Stock>(driver.new_uid(), stock, StockEvent::Take), Ok(Sent::Done))
            })
        })
        .collect();
    let taken = takers.into_iter().map(|taker| taker.join().unwrap()).filter(|taken| *taken).count();
    assert_eq!(taken, 3);
    assert_eq!(driver.state::<Stock>(stock).unwrap().unwrap().left, 0);
}

// ---- routes and timers --------------------------------------------------------------------

#[test]
fn routes_wait_in_the_outbox_and_keep_the_order_of_their_steps() {
    let (driver, ..) = fresh("route-order");
    let (from, to) = (driver.new_key(), driver.new_key());
    for note in ["1", "2", "3"] {
        send(&driver, from, Relay(to, note.into()));
    }
    assert!(driver.state::<Probe>(to).unwrap().is_none());
    assert_eq!(driver.run_steps().unwrap().done, 3);
    assert_eq!(notes(&driver, to), ["1", "2", "3"]);
}

#[test]
fn a_timer_fires_when_due_and_can_be_replaced_or_cancelled() {
    let (driver, clock, ..) = fresh("timers");
    let (probe, other) = (driver.new_key(), driver.new_key());
    send(&driver, probe, Remind(at(20)));
    send(&driver, probe, Remind(at(10)));
    send(&driver, other, Remind(at(10)));
    send(&driver, other, Forget);
    clock.advance_to(at(9));
    driver.run_until_idle().unwrap();
    assert!(notes(&driver, probe).is_empty());
    clock.advance_to(at(30));
    driver.run_until_idle().unwrap();
    // Due at 10, run at 30: the event carries the due time, the step time is when the
    // driver got to it (D59, item 8).
    assert_eq!(notes(&driver, probe), ["tick late by 20"]);
    assert!(notes(&driver, other).is_empty());
}

#[test]
fn a_timer_due_when_a_routed_event_was_produced_fires_before_it() {
    let (driver, clock, ..) = fresh("timer-before-route");
    let (from, to) = (driver.new_key(), driver.new_key());
    send(&driver, to, Remind(at(10)));
    clock.advance_to(at(20));
    send(&driver, from, Relay(to, "routed".into()));
    driver.run_steps().unwrap();
    assert_eq!(notes(&driver, to), ["tick late by 10", "routed"]);
}

#[test]
fn a_timer_due_after_a_routed_event_was_produced_waits() {
    let (driver, clock, ..) = fresh("timer-after-route");
    let (from, to) = (driver.new_key(), driver.new_key());
    send(&driver, to, Remind(at(30)));
    clock.advance_to(at(20));
    send(&driver, from, Relay(to, "routed".into()));
    driver.run_steps().unwrap();
    assert_eq!(notes(&driver, to), ["routed"]);
}

#[test]
fn a_rejected_route_is_stuck_and_holds_back_its_receiver_only() {
    let (driver, ..) = fresh("stuck");
    let (from, to, bystander) = (driver.new_key(), driver.new_key(), driver.new_key());
    send(&driver, to, Note("start".into()));
    send(&driver, from, RelayRefuse(to));
    send(&driver, from, Relay(to, "after".into()));
    send(&driver, from, Relay(bystander, "other".into()));
    driver.run_until_idle().unwrap();
    assert_eq!(notes(&driver, to), ["start"]);
    assert_eq!(notes(&driver, bystander), ["other"]);
    let stuck = driver.stuck().unwrap();
    assert_eq!(stuck.len(), 1);
    assert!(stuck[0].entry.starts_with("route #"), "{:?}", stuck[0]);
    assert!(stuck[0].error.contains("nobody waits"), "{:?}", stuck[0]);
}

#[test]
fn a_route_to_a_name_reaches_the_named_entity() {
    let (driver, ..) = fresh("named");
    let label = Label("gold".into());
    assert!(matches!(
        driver.send_named::<Badge>(driver.new_uid(), label.clone(), BadgeEvent::Claim("ann".into())).unwrap(),
        Sent::Done
    ));
    let again = driver.send_named::<Badge>(driver.new_uid(), label.clone(), BadgeEvent::Claim("bob".into()));
    assert!(matches!(again.unwrap(), Sent::Rejected(Taken)));
    let probe = driver.new_key();
    send(&driver, probe, Mark(label.clone(), "shiny".into()));
    driver.run_steps().unwrap();
    let badge = driver.state_named::<Badge>(&label).unwrap().unwrap();
    assert_eq!((badge.holder.as_str(), badge.marks.as_slice()), ("ann", ["shiny".to_owned()].as_slice()));
    assert!(driver.state_named::<Badge>(&Label("silver".into())).unwrap().is_none());
}

// ---- commands -----------------------------------------------------------------------------

#[test]
fn a_command_reaches_its_executor_and_the_reply_is_a_step() {
    let (driver, _, heard, _) = fresh("executor");
    let probe = driver.new_key();
    send(&driver, probe, Say("hello".into()));
    send(&driver, probe, Say("quiet".into()));
    assert_eq!(driver.run_commands().unwrap().done, 2);
    assert_eq!(*heard.lock().unwrap(), ["hello (attempt 1)", "quiet (attempt 1)"]);
    assert_eq!(notes(&driver, probe), ["spoken hello"]);
    assert_eq!(driver.run_commands().unwrap().done, 0);
}

#[test]
fn a_failed_command_runs_again_after_its_delay_and_replies_once() {
    let (driver, clock, heard, _) = fresh("retry");
    let probe = driver.new_key();
    send(&driver, probe, Say("flaky".into()));
    driver.run_until_idle().unwrap();
    assert!(notes(&driver, probe).is_empty());
    clock.advance_to(at(4));
    driver.run_until_idle().unwrap();
    assert_eq!(heard.lock().unwrap().len(), 1);
    clock.advance_to(at(5));
    driver.run_until_idle().unwrap();
    assert_eq!(*heard.lock().unwrap(), ["flaky (attempt 1)", "flaky (attempt 2)"]);
    assert_eq!(notes(&driver, probe), ["spoken flaky"]);
}

#[test]
fn a_command_that_keeps_failing_does_not_hold_the_call() {
    let (driver, _, heard, _) = fresh("stubborn");
    let probe = driver.new_key();
    send(&driver, probe, Say("stubborn".into()));
    send(&driver, probe, Say("hello".into()));
    assert_eq!(driver.run_commands().unwrap().done, 1);
    driver.run_until_idle().unwrap();
    assert_eq!(notes(&driver, probe), ["spoken hello"]);
    assert_eq!(heard.lock().unwrap()[0], "stubborn (attempt 1)");
}

// ---- queries ------------------------------------------------------------------------------

/// A small deterministic generator, so that a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }
}

fn rows(answer: &hk_query::Rows<Item>) -> Vec<(Key<Goods>, ItemRow)> {
    answer.iter().map(|(key, row)| (key, row.clone())).collect()
}

#[test]
fn answers_from_stored_rows_equal_the_reference_answers() {
    for seed in 1..=5 {
        let (driver, ..) = fresh(&format!("reference-{seed}"));
        let mut sim = Sim::starting_at(at(0));
        let mut random = Random(seed * 7919);
        let people: Vec<Key<Person>> = (0..4).map(|_| driver.new_key()).collect();
        let mut items: Vec<Key<Goods>> = Vec::new();
        for _ in 0..60 {
            let event = match random.below(3) {
                0 => ItemEvent::Open(people[random.below(4) as usize]),
                1 => ItemEvent::Close,
                _ => ItemEvent::Withdraw,
            };
            let item = match (event, items.is_empty()) {
                (ItemEvent::Open(_), _) | (_, true) => driver.new_key(),
                (_, false) => items[random.below(items.len() as u64) as usize],
            };
            items.push(item);
            driver.send::<Item>(driver.new_uid(), item, event).unwrap();
            sim.send::<Item>(item, event).unwrap();
        }
        for person in &people {
            let query = || Query::by(OWNER, *person);
            assert_eq!(rows(&driver.answer(query()).unwrap()), rows(&sim.answer(query())), "seed {seed}");
        }
        for open in [true, false] {
            let query = || Query::<Item>::by(OPEN, open);
            assert_eq!(rows(&driver.answer(query()).unwrap()), rows(&sim.answer(query())), "seed {seed}");
        }
    }
}

#[test]
fn a_query_by_an_unlisted_column_is_a_kernel_error() {
    let (driver, ..) = fresh("unlisted");
    let answer = driver.answer(Query::<Item>::by(UNLISTED, true));
    assert!(matches!(answer, Err(DriverError::Kernel(KernelError::UnlistedColumn("unlisted")))));
}

#[test]
fn facts_come_from_stored_rows_and_go_to_the_input_log() {
    let (driver, _, _, path) = fresh("facts");
    let (person, probe) = (driver.new_key(), driver.new_key());
    for _ in 0..2 {
        driver.send::<Item>(driver.new_uid(), driver.new_key(), ItemEvent::Open(person)).unwrap();
    }
    send(&driver, probe, Count(person));
    assert_eq!(notes(&driver, probe), ["count 2"]);
    let facts: String = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("SELECT facts FROM input WHERE machine = 'probe'", [], |row| row.get(0))
        .unwrap();
    let facts: serde_json::Value = serde_json::from_str(&facts).unwrap();
    assert_eq!(facts[0]["collection"], "item");
    assert_eq!(facts[0]["column"], "owner");
    assert_eq!(facts[0]["rows"].as_array().unwrap().len(), 2);
}

// ---- start --------------------------------------------------------------------------------

#[test]
fn rows_are_rebuilt_at_start() {
    let (driver, clock, heard, path) = fresh("reindex");
    let person = driver.new_key();
    driver.send::<Item>(driver.new_uid(), driver.new_key(), ItemEvent::Open(person)).unwrap();
    drop(driver);
    sql(&path, "DELETE FROM row; DELETE FROM row_column;");
    let driver = start(&path, &clock, &heard);
    assert_eq!(driver.answer(items_of(person)).unwrap().len(), 1);
}

#[test]
fn stored_data_that_no_longer_decodes_fails_the_start() {
    let (driver, clock, heard, path) = fresh("undecodable");
    send(&driver, driver.new_key(), Note("one".into()));
    drop(driver);
    sql(&path, "UPDATE entity SET state = '{\"notes\": 7}'");
    let started = Driver::open(&path, clock.clone()).machine::<Probe>("probe").start();
    assert!(matches!(started, Err(DriverError::Data(_))));
    let _ = heard;
}

#[test]
fn stored_data_of_an_unregistered_machine_fails_the_start() {
    let (driver, clock, _, path) = fresh("unregistered");
    send(&driver, driver.new_key(), Note("one".into()));
    drop(driver);
    let started = Driver::open(&path, clock).machine::<Item>("item").start();
    assert!(matches!(started, Err(DriverError::Wiring(_))));
}

#[test]
fn wiring_twice_under_one_name_fails_the_start() {
    let path = database("twice");
    let started =
        Driver::open(&path, ManualClock::starting_at(at(0))).machine::<Probe>("x").machine::<Item>("x").start();
    assert!(matches!(started, Err(DriverError::Wiring(_))));
}

// ---- identifiers --------------------------------------------------------------------------

#[test]
fn keys_from_clients_are_parsed_from_decimal_strings() {
    let key = Key::<Thing>::try_from("123").unwrap();
    assert_eq!(serde_json::to_string(&key).unwrap(), "\"123\"");
    assert_eq!(serde_json::from_str::<Key<Thing>>("\"123\"").unwrap(), key);
    for malformed in ["", "-1", "+1", " 1", "1a", "340282366920938463463374607431768211456"] {
        assert!(Key::<Thing>::try_from(malformed).is_err(), "{malformed:?}");
    }
    assert!(serde_json::from_str::<Key<Thing>>("123").is_err());
}

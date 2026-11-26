//! Measurements of the driver and the simulator, to compare before and after a change
//! (`TODO_OPTIMIZATION.md` at the repository root). Not a test: it prints a table.
//!
//! - `cargo bench -p hk-driver` measures on disk, in the target directory: every commit
//!   pays for `fsync`.
//! - `HK_BENCH_DIR=/tmp cargo bench -p hk-driver` measures on a tmpfs, where `fsync` is
//!   free: what the driver itself costs.
//!
//! Each case measures the cost of one operation once the database is in a given shape,
//! so that a change shows up as a change of one number.

#[path = "../tests/probe/mod.rs"]
mod probe;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant as Clock};

use hk_core::Key;
use hk_core::testing::Sim;
use hk_driver::{Driver, ManualClock};
use probe::*;

fn main() {
    let dir = std::env::var_os("HK_BENCH_DIR").map(PathBuf::from).unwrap_or_else(|| env!("CARGO_TARGET_TMPDIR").into());
    println!("hk-driver bench, databases in {}", dir.display());
    println!("{:<52} {:>6} {:>12} {:>12} {:>10}", "case", "n", "total", "each", "per second");
    simulator();
    steps(&dir);
    big_state(&dir);
    routes(&dir);
    timers(&dir);
    commands(&dir);
    queries(&dir);
}

fn report(case: &str, n: u32, total: Duration) {
    let each = total / n.max(1);
    let per_second = f64::from(n) / total.as_secs_f64();
    println!("{case:<52} {n:>6} {:>12} {:>12} {per_second:>10.0}", format!("{total:.2?}"), format!("{each:.2?}"));
}

fn measure(case: &str, n: u32, mut work: impl FnMut()) {
    let started = Clock::now();
    for _ in 0..n {
        work();
    }
    report(case, n, started.elapsed());
}

fn fresh(dir: &Path, case: &str) -> (Driver, ManualClock) {
    let (driver, clock, ..) = fresh_in(dir, case);
    (driver, clock)
}

fn simulator() {
    let mut sim = Sim::starting_at(at(0));
    measure("simulator: a step that creates an entity", 10_000, || {
        let key = sim.new_key::<Thing>();
        sim.send::<Probe>(key, Note("x".into())).unwrap();
    });
    let one = sim.new_key::<Thing>();
    measure("simulator: a step of one entity", 10_000, || {
        sim.send::<Probe>(one, Note("x".into())).unwrap();
    });
}

fn steps(dir: &Path) {
    let (driver, _) = fresh(dir, "bench-steps");
    measure("driver: a step that creates an entity", 200, || {
        send(&driver, driver.new_key(), Note("x".into()));
    });
    let one = driver.new_key();
    measure("driver: a step of one small entity", 200, || {
        send(&driver, one, Note("x".into()));
    });
}

/// The whole state is decoded and written again on every step.
fn big_state(dir: &Path) {
    let (driver, _) = fresh(dir, "bench-state");
    for notes in [1_000, 5_000] {
        let probe = driver.new_key();
        send(&driver, probe, Fill(notes, 200));
        let kilobytes = notes * 200 / 1000;
        measure(&format!("driver: a step of an entity of {kilobytes} KB"), 100, || {
            send(&driver, probe, Note("x".into()));
        });
    }
}

/// Delivery should cost the same per route whatever the length of the outbox.
fn routes(dir: &Path) {
    let (driver, _) = fresh(dir, "bench-routes");
    for backlog in [200, 800] {
        let (from, to) = (driver.new_key(), driver.new_key::<Thing>());
        send(&driver, from, RelayMany(to, backlog));
        let started = Clock::now();
        driver.run_steps().unwrap();
        report(&format!("driver: deliver a route, {backlog} waiting"), backlog, started.elapsed());
    }
}

/// Scheduling should not slow down with the number of stored timers.
fn timers(dir: &Path) {
    let (driver, _) = fresh(dir, "bench-timers");
    for stored in [0, 500] {
        for _ in 0..stored {
            send(&driver, driver.new_key(), Remind(at(1_000_000)));
        }
        measure(&format!("driver: schedule a timer, {stored} more stored"), 100, || {
            send(&driver, driver.new_key(), Remind(at(1_000_000)));
        });
    }
}

/// A command is taken in one transaction and closed in another.
fn commands(dir: &Path) {
    let (driver, _) = fresh(dir, "bench-commands");
    let n = 100;
    for _ in 0..n {
        send(&driver, driver.new_key(), Say("quiet".into()));
    }
    let started = Clock::now();
    driver.run_commands().unwrap();
    report("driver: run a command with no reply", n, started.elapsed());
}

fn queries(dir: &Path) {
    let (driver, clock, heard, path) = fresh_in(dir, "bench-queries");
    let person: Key<Person> = driver.new_key();
    let rows = 300;
    for _ in 0..rows {
        driver.send::<Item>(driver.new_uid(), driver.new_key(), ItemEvent::Open(person)).unwrap();
    }
    measure(&format!("driver: a query answered with {rows} rows"), 100, || {
        driver.answer(items_of(person)).unwrap();
    });
    let probe = driver.new_key();
    measure(&format!("driver: a step with a fact of {rows} rows"), 100, || {
        send(&driver, probe, Count(person));
    });
    // Start decodes every stored state and rewrites every row (D58, item 5).
    drop(driver);
    let started = Clock::now();
    let restarted = start(&path, &clock, &heard);
    report(&format!("driver: start with {} entities", rows + 1), 1, started.elapsed());
    drop(restarted);
}

//! Background work: timers, routed events and commands (D22, D23, D43, D54, D58).
//!
//! Each routed event, timer firing and executor reply is a step of its own, in its own
//! transaction. A kernel error on one of them marks it stuck instead of committing it,
//! and later routed events for the same entity wait behind it, so that their order holds
//! (D58, item 4).

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use hk_core::__driver::event_uid_from_raw;
use hk_core::Instant;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::driver::{Driver, Progress, Retry, Stuck};
use crate::error::DriverError;
use crate::ids::{blob, derived, from_blob};
use crate::step::{key_of_name, panic_message};

/// How long a command is held by the executor that took it. After that another worker
/// may take it again: delivery is at least once.
const LEASE_SECONDS: i64 = 60;

/// How many routed events are read from the outbox at once.
const PAGE: i64 = 256;

struct RouteEntry {
    seq: i64,
    produced_at: i64,
    target: String,
    target_key: Option<Vec<u8>>,
    target_name: Option<Vec<u8>>,
    body: String,
    stuck: bool,
}

struct TimerEntry {
    machine: String,
    key: Vec<u8>,
    timer: String,
    due: i64,
    seq: i64,
}

/// What became of one command.
enum Ran {
    /// Replied to, or stuck: it left the queue of due commands.
    Closed,
    /// It will be tried again later.
    Retried,
}

/// What became of one piece of work.
enum Done {
    Committed,
    /// The kernel failed on it; it is marked stuck.
    Stuck,
}

impl Driver {
    /// Delivers routed events and fires due timers, each as a step of its own, until none
    /// are left. Before a routed event, the receiver's timers due at or before the step
    /// time that produced it fire first (D43). Routes go in the order of the steps that
    /// produced them (D54).
    pub fn run_steps(&self) -> Result<Progress, DriverError> {
        let mut done = 0;
        loop {
            let round = self.deliver_routes()? + self.fire_due_timers()?;
            if round == 0 {
                return Ok(Progress { done });
            }
            done += round;
        }
    }

    /// Hands commands waiting in the outbox to their executors, at least once each, until
    /// none are due.
    /// Each command is taken at most once per call, so an executor that keeps failing
    /// cannot hold the call. `done` counts closed commands, not failed attempts.
    pub fn run_commands(&self) -> Result<Progress, DriverError> {
        let (mut done, mut after) = (0, 0);
        while let Some((seq, ran)) = self.run_next_command(after)? {
            after = seq;
            if let Ran::Closed = ran {
                done += 1;
            }
        }
        Ok(Progress { done })
    }

    /// For tests: `run_steps` and `run_commands` until neither has anything to do.
    pub fn run_until_idle(&self) -> Result<(), DriverError> {
        while self.run_steps()?.done + self.run_commands()?.done > 0 {}
        Ok(())
    }

    /// Outbox entries and timers the driver stopped on, oldest first.
    pub fn stuck(&self) -> Result<Vec<Stuck>, DriverError> {
        let conn = self.inner.lock();
        let mut found = Vec::new();
        let mut outbox =
            conn.prepare("SELECT seq, kind, target, stuck FROM outbox WHERE stuck IS NOT NULL ORDER BY seq")?;
        for entry in outbox.query_map([], |row| {
            Ok(Stuck {
                entry: format!(
                    "{} #{} to {:?}",
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(2)?
                ),
                error: row.get(3)?,
            })
        })? {
            found.push(entry?);
        }
        let mut timers = conn.prepare("SELECT machine, stuck FROM timer WHERE stuck IS NOT NULL ORDER BY due, seq")?;
        for entry in timers.query_map([], |row| {
            Ok(Stuck { entry: format!("timer of {:?}", row.get::<_, String>(0)?), error: row.get(1)? })
        })? {
            found.push(entry?);
        }
        Ok(found)
    }

    // ---- routed events -------------------------------------------------------------------

    /// One pass over the routed events in the outbox, in order and a page at a time, so
    /// its cost grows with the length of the outbox, not with its square. Events that
    /// deliveries add have later numbers and are reached in the same pass. How many steps
    /// ran, stuck ones included.
    fn deliver_routes(&self) -> Result<usize, DriverError> {
        // Receivers with a stuck event or timer: their later events wait.
        let mut blocked = HashSet::new();
        let (mut done, mut after) = (0, 0);
        loop {
            let page = self.routes_after(after)?;
            let Some(last) = page.last() else { return Ok(done) };
            after = last.seq;
            for route in page {
                let receiver = (route.target.clone(), route.target_key.clone(), route.target_name.clone());
                if route.stuck || blocked.contains(&receiver) {
                    blocked.insert(receiver);
                    continue;
                }
                let conn = self.inner.lock();
                // The receiver's timers due by the time the event was produced fire first (D43).
                if let Some(key) = receiver_key(&conn, &route, false)? {
                    while let Some(timer) = self.timer_before(&conn, &route.target, key, route.produced_at)? {
                        if timer.seq < 0 {
                            blocked.insert(receiver.clone());
                            break;
                        }
                        done += 1;
                        self.fire(&conn, timer)?;
                    }
                }
                if blocked.contains(&receiver) {
                    continue;
                }
                done += 1;
                if let Done::Stuck = self.deliver(&conn, &route)? {
                    blocked.insert(receiver);
                }
            }
        }
    }

    fn routes_after(&self, after: i64) -> Result<Vec<RouteEntry>, DriverError> {
        let conn = self.inner.lock();
        let mut select = conn.prepare_cached(
            "SELECT seq, produced_at, target, target_key, target_name, body, stuck IS NOT NULL
             FROM outbox WHERE kind = 'route' AND seq > ?1 ORDER BY seq LIMIT ?2",
        )?;
        let routes = select.query_map(params![after, PAGE], |row| {
            Ok(RouteEntry {
                seq: row.get(0)?,
                produced_at: row.get(1)?,
                target: row.get(2)?,
                target_key: row.get(3)?,
                target_name: row.get(4)?,
                body: row.get(5)?,
                stuck: row.get(6)?,
            })
        })?;
        Ok(routes.collect::<Result<_, _>>()?)
    }

    /// The receiver's earliest timer due at or before `up_to` (D43). A stuck one comes
    /// back with a negative `seq`: the routed event must wait for it.
    fn timer_before(
        &self,
        conn: &Connection,
        machine: &str,
        key: u128,
        up_to: i64,
    ) -> Result<Option<TimerEntry>, DriverError> {
        let found = conn
            .query_row(
                "SELECT machine, key, timer, seq, stuck IS NOT NULL, due FROM timer
                 WHERE machine = ?1 AND key = ?2 AND due <= ?3 ORDER BY due, seq LIMIT 1",
                params![machine, blob(key), up_to],
                |row| {
                    let stuck: bool = row.get(4)?;
                    let seq: i64 = row.get(3)?;
                    Ok(TimerEntry {
                        machine: row.get(0)?,
                        key: row.get(1)?,
                        timer: row.get(2)?,
                        due: row.get(5)?,
                        seq: if stuck { -1 } else { seq },
                    })
                },
            )
            .optional()?;
        Ok(found)
    }

    fn deliver(&self, conn: &Connection, route: &RouteEntry) -> Result<Done, DriverError> {
        let uid = event_uid_from_raw(derived("hk.route", &route.seq.to_string()));
        let attempt = in_transaction(conn, |tx| {
            let entry = self.inner.registry.machine_named(&route.target)?;
            let key = receiver_key(tx, route, true)?;
            let key = key.ok_or_else(|| DriverError::Data("a routed event without a receiver".into()))?;
            (entry.deliver)(&self.inner, tx, key, &route.body, uid)?;
            tx.execute("DELETE FROM outbox WHERE seq = ?1", params![route.seq])?;
            Ok(())
        });
        settle(conn, attempt, "UPDATE outbox SET stuck = ?1 WHERE seq = ?2", route.seq)
    }

    // ---- timers --------------------------------------------------------------------------

    /// Fires every timer due now, earliest first. How many fired.
    fn fire_due_timers(&self) -> Result<usize, DriverError> {
        let mut done = 0;
        while self.fire_next_timer()? {
            done += 1;
        }
        Ok(done)
    }

    /// Fires the earliest timer due now. Whether there was one.
    fn fire_next_timer(&self) -> Result<bool, DriverError> {
        let conn = self.inner.lock();
        let now = self.inner.clock.now().seconds();
        let due = conn
            .query_row(
                "SELECT machine, key, timer, seq, due FROM timer WHERE due <= ?1 AND stuck IS NULL ORDER BY due, seq LIMIT 1",
                params![now],
                |row| {
                    Ok(TimerEntry {
                        machine: row.get(0)?,
                        key: row.get(1)?,
                        timer: row.get(2)?,
                        due: row.get(4)?,
                        seq: row.get(3)?,
                    })
                },
            )
            .optional()?;
        match due {
            Some(timer) => {
                self.fire(&conn, timer)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// A timer firing is a step with its own UID; the timer row goes in the same
    /// transaction (D22).
    fn fire(&self, conn: &Connection, timer: TimerEntry) -> Result<Done, DriverError> {
        let key = from_blob(&timer.key).ok_or_else(|| DriverError::Data("a malformed key".into()))?;
        let uid = event_uid_from_raw(derived("hk.timer", &format!("{}/{key}/{}", timer.machine, timer.seq)));
        let attempt = in_transaction(conn, |tx| {
            tx.execute(
                "DELETE FROM timer WHERE machine = ?1 AND key = ?2 AND timer = ?3",
                params![timer.machine, timer.key, timer.timer],
            )?;
            let entry = self.inner.registry.machine_named(&timer.machine)?;
            (entry.fire)(&self.inner, tx, key, &timer.timer, Instant::from_seconds(timer.due), uid)
        });
        match attempt {
            Ok(()) => Ok(Done::Committed),
            Err(DriverError::Storage(error)) => Err(DriverError::Storage(error)),
            Err(error) => {
                conn.execute(
                    "UPDATE timer SET stuck = ?1 WHERE machine = ?2 AND key = ?3 AND timer = ?4",
                    params![error.to_string(), timer.machine, timer.key, timer.timer],
                )?;
                Ok(Done::Stuck)
            }
        }
    }

    // ---- commands ------------------------------------------------------------------------

    /// Takes the first due command after `after`, runs its executor outside the lock, and
    /// stores the result. Its number and what became of it, if there was one.
    fn run_next_command(&self, after: i64) -> Result<Option<(i64, Ran)>, DriverError> {
        let now = self.inner.clock.now().seconds();
        let taken = {
            let conn = self.inner.lock();
            in_transaction(&conn, |tx| {
                let found = tx
                    .query_row(
                        "SELECT seq, target, body, attempts FROM outbox
                         WHERE kind = 'execute' AND stuck IS NULL AND (not_before IS NULL OR not_before <= ?1)
                           AND seq > ?2
                         ORDER BY seq LIMIT 1",
                        params![now, after],
                        |row| {
                            Ok((
                                row.get::<_, i64>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, u32>(3)?,
                            ))
                        },
                    )
                    .optional()?;
                if let Some((seq, ..)) = &found {
                    tx.execute(
                        "UPDATE outbox SET attempts = attempts + 1, not_before = ?1 WHERE seq = ?2",
                        params![now.saturating_add(LEASE_SECONDS), seq],
                    )?;
                }
                Ok(found)
            })?
        };
        let Some((seq, target, body, attempts)) = taken else { return Ok(None) };

        let executor = self
            .inner
            .registry
            .executor_names
            .get(target.as_str())
            .and_then(|id| self.inner.registry.executors.get(id));
        let result = match executor {
            None => Err(DriverError::Wiring(format!("no executor {target:?} is registered"))),
            // The executor is shell code: a panic is a transient failure, retried after the lease.
            Some(executor) => {
                match catch_unwind(AssertUnwindSafe(|| (executor.run)(&body, attempts.saturating_add(1)))) {
                    Ok(result) => result,
                    Err(panic) => {
                        eprintln!("hk-driver: the executor {target:?} panicked: {}", panic_message(panic.as_ref()));
                        return Ok(Some((seq, Ran::Retried)));
                    }
                }
            }
        };

        let conn = self.inner.lock();
        match result {
            Ok(Ok(reply)) => {
                let uid = event_uid_from_raw(derived("hk.reply", &seq.to_string()));
                let attempt = in_transaction(&conn, |tx| {
                    if let Some(step) = reply.0 {
                        step(&self.inner, tx, uid)?;
                    }
                    tx.execute("DELETE FROM outbox WHERE seq = ?1", params![seq])?;
                    Ok(())
                });
                settle(&conn, attempt, "UPDATE outbox SET stuck = ?1 WHERE seq = ?2", seq)?;
                Ok(Some((seq, Ran::Closed)))
            }
            Ok(Err(Retry { after })) => {
                let at = Instant::from_seconds(now).saturating_add(after).seconds();
                conn.execute("UPDATE outbox SET not_before = ?1 WHERE seq = ?2", params![at, seq])?;
                Ok(Some((seq, Ran::Retried)))
            }
            Err(error) => {
                settle::<()>(&conn, Err(error), "UPDATE outbox SET stuck = ?1 WHERE seq = ?2", seq)?;
                Ok(Some((seq, Ran::Closed)))
            }
        }
    }
}

/// The key of the receiver of a routed event. A name seen for the first time gets a key
/// only if `issue` is set: before delivery there is nothing to look up for it.
fn receiver_key(conn: &Connection, route: &RouteEntry, issue: bool) -> Result<Option<u128>, DriverError> {
    match (&route.target_key, &route.target_name) {
        (Some(key), _) => Ok(from_blob(key)),
        (None, Some(name)) => key_of_name(conn, &route.target, name, issue),
        (None, None) => Ok(None),
    }
}

fn in_transaction<T>(
    conn: &Connection,
    work: impl FnOnce(&Connection) -> Result<T, DriverError>,
) -> Result<T, DriverError> {
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let result = work(&tx)?;
    tx.commit()?;
    Ok(result)
}

/// A committed piece of work, or one marked stuck with its error. A storage error is
/// not the kernel's: it goes to the caller and the work is tried again later.
fn settle<T>(conn: &Connection, attempt: Result<T, DriverError>, mark: &str, seq: i64) -> Result<Done, DriverError> {
    match attempt {
        Ok(_) => Ok(Done::Committed),
        Err(DriverError::Storage(error)) => Err(DriverError::Storage(error)),
        Err(error) => {
            conn.execute(mark, params![error.to_string(), seq])?;
            Ok(Done::Stuck)
        }
    }
}

//! Differential tests for the alarm writers (#1441). `old_failed` and `old_backfilled` are frozen copies of `failed` and
//! `backfilled` from before the health refactor. Both run against a store that records every call it gets and can be told
//! to fail the nth audit write, the nth census, or the transaction itself; the live code must make the same calls in the
//! same order with the same arguments and leave the same rows, in every case. The Kani proofs and the echo guard do not
//! cover this module; these tests are what pins its behaviour through the refactor.

use super::alarm::{self, ACTION, CEILING, FAILED};
use super::*;
use crate::domain::{AuditRecord, Error, Result};
use crate::store::areas::PolicyStore;
use crate::store::{Census, NewAudit, SqliteStore};
use std::cell::{Cell, RefCell};

const NOW: i64 = 5_000_000;

struct Probe {
    inner: SqliteStore,
    log: RefCell<Vec<String>>,
    audits: Cell<usize>,
    censuses: Cell<usize>,
    fail_audit_at: Option<usize>,
    fail_census_at: Option<usize>,
    fail_transaction: bool,
}

impl Probe {
    fn new(
        fail_audit_at: Option<usize>,
        fail_census_at: Option<usize>,
        fail_transaction: bool,
    ) -> Probe {
        Probe {
            inner: SqliteStore::open_in_memory().unwrap(),
            log: RefCell::new(Vec::new()),
            audits: Cell::new(0),
            censuses: Cell::new(0),
            fail_audit_at,
            fail_census_at,
            fail_transaction,
        }
    }

    /// Rows already in the window before the writer runs (written on the inner store, so not in the log).
    fn seeded(self, failures: usize) -> Probe {
        for i in 0..failures {
            let text = format!("failures=1 terminal=ttys{}/s{i}", i % 7);
            self.inner
                .record_audit(&NewAudit::new(FAILED, "", &text), NOW - 100 - i as i64)
                .unwrap();
        }
        self
    }

    fn rows(&self) -> Vec<String> {
        let mut rows: Vec<String> = self
            .inner
            .audit_log(10_000)
            .unwrap()
            .into_iter()
            .map(|a: AuditRecord| format!("{} {} {} {}", a.action, a.target, a.detail, a.ts))
            .collect();
        rows.sort();
        rows
    }

    fn outcome(&self) -> (Vec<String>, Vec<String>) {
        (self.log.borrow().clone(), self.rows())
    }
}

impl PolicyStore for Probe {
    fn record_audit(&self, e: &NewAudit, n: i64) -> Result<()> {
        let i = self.audits.get();
        self.audits.set(i + 1);
        self.log
            .borrow_mut()
            .push(format!("audit {} {} {} {n}", e.action, e.target, e.detail));
        if self.fail_audit_at == Some(i) {
            return Err(Error::Backend("audit write failed".into()));
        }
        self.inner.record_audit(e, n)
    }
    fn audit_log(&self, l: usize) -> Result<Vec<AuditRecord>> {
        self.inner.audit_log(l)
    }
    fn last_audit_ts(&self, a: &str, t: &str, s: i64) -> Result<Option<i64>> {
        self.inner.last_audit_ts(a, t, s)
    }
    fn audit_census(&self, c: &Census) -> Result<(u64, u64)> {
        let i = self.censuses.get();
        self.censuses.set(i + 1);
        self.log.borrow_mut().push(format!(
            "census {} {:?} since={} until={} cap={}",
            c.action, c.targets, c.since, c.until, c.cap
        ));
        if self.fail_census_at == Some(i) {
            return Err(Error::Backend("census failed".into()));
        }
        self.inner.audit_census(c)
    }
    fn policy_get(&self, k: &str) -> Result<Option<String>> {
        self.inner.policy_get(k)
    }
    fn policy_set(&self, k: &str, v: Option<&str>, n: i64) -> Result<()> {
        self.inner.policy_set(k, v, n)
    }
    fn reserved_policy_set(&self, c: &ProofCap, k: &str, v: Option<&str>, n: i64) -> Result<()> {
        self.inner.reserved_policy_set(c, k, v, n)
    }
    fn atomically(&self, act: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        self.log.borrow_mut().push("begin".into());
        if self.fail_transaction {
            return Err(Error::Backend("no transaction".into()));
        }
        let r = self.inner.atomically(act);
        self.log.borrow_mut().push(format!(
            "end {}",
            if r.is_ok() { "ok" } else { "rolled back" }
        ));
        r
    }
}

// ---- frozen copies -----------------------------------------------------------------------------------------------

fn old_query_until(now: i64, cap: u64, until: i64) -> Census<'static> {
    Census {
        action: FAILED,
        targets: &["", "recovery"],
        since: alarm::since(now),
        until,
        cap,
    }
}

fn old_failed<S: PolicyStore + ?Sized>(store: &S, target: &str, text: &str, at: i64) {
    let row = NewAudit::new(FAILED, target, text);
    let done = store.atomically(&mut || {
        store.record_audit(&row, at)?;
        if let Ok((n, terminals)) = store.audit_census(&old_query_until(at, CEILING + 1, i64::MAX))
            && n == CEILING
        {
            store.record_audit(
                &NewAudit::new(ACTION, "alarm", &alarm::detail(n, terminals)),
                at,
            )?;
        }
        Ok(())
    });
    if done.is_err() {
        let _ = store.record_audit(&row, at);
    }
}

fn old_backfilled<S: PolicyStore + ?Sized>(
    store: &S,
    target: &str,
    text: &str,
    times: &[i64],
    now: i64,
) {
    let cap = 2 * CEILING;
    let write = |s: &S| -> Result<()> {
        let before = s
            .audit_census(&old_query_until(now, cap, now))
            .map(|c| c.0)
            .ok();
        for at in times {
            s.record_audit(&NewAudit::new(FAILED, target, text), *at)?;
        }
        if let Some(before) = before
            && before < CEILING
            && let Ok((n, terminals)) = s.audit_census(&old_query_until(now, cap, now))
            && n >= CEILING
        {
            s.record_audit(
                &NewAudit::new(ACTION, "alarm", &alarm::detail(n, terminals)),
                now,
            )?;
        }
        Ok(())
    };
    if store.atomically(&mut || write(store)).is_err() {
        for at in times {
            let _ = store.record_audit(&NewAudit::new(FAILED, target, text), *at);
        }
    }
}

// ---- the matrix --------------------------------------------------------------------------------------------------

/// Every failure injection the writers can meet: none, the nth audit write, the nth census, the transaction.
fn faults() -> Vec<(Option<usize>, Option<usize>, bool)> {
    let mut v = vec![(None, None, false), (None, None, true)];
    for i in 0..4 {
        v.push((Some(i), None, false));
    }
    for j in 0..3 {
        v.push((None, Some(j), false));
    }
    v.push((Some(1), Some(0), false));
    v.push((Some(0), Some(1), false));
    v
}

#[test]
fn a_failed_proof_writes_the_same_calls_and_rows_as_the_original_in_every_case() {
    let c = CEILING as usize;
    let mut crossings = 0;
    for seeded in [0, c - 1, c, c + 1] {
        for (fa, fc, ft) in faults() {
            for (target, at) in [("", NOW), ("recovery", NOW + 500), ("", NOW - 90_000)] {
                let (new, old) = (
                    Probe::new(fa, fc, ft).seeded(seeded),
                    Probe::new(fa, fc, ft).seeded(seeded),
                );
                alarm::failed(&new, target, "failures=1 terminal=ttys9/s9", at);
                old_failed(&old, target, "failures=1 terminal=ttys9/s9", at);
                assert_eq!(
                    new.outcome(),
                    old.outcome(),
                    "seeded={seeded} audit={fa:?} census={fc:?} tx={ft} target={target:?} at={at}"
                );
                crossings += usize::from(new.rows().iter().any(|r| r.starts_with(ACTION)));
            }
        }
    }
    assert!(
        crossings > 5,
        "the matrix never raised the alarm: {crossings}"
    );
}

fn time_lists() -> Vec<Vec<i64>> {
    vec![
        vec![],
        vec![NOW - 10],
        vec![NOW - 10, NOW - 5],
        vec![NOW - 90_000],
        vec![NOW - 90_000, NOW - 10, NOW],
        (0..CEILING as i64).map(|i| NOW - 1 - i).collect(),
    ]
}

#[test]
fn a_backfill_writes_the_same_calls_and_rows_as_the_original_in_every_case() {
    let c = CEILING as usize;
    let mut crossings = 0;
    let mut under = 0;
    for seeded in [0, c - 2, c] {
        for (fa, fc, ft) in faults() {
            for times in time_lists() {
                let (new, old) = (
                    Probe::new(fa, fc, ft).seeded(seeded),
                    Probe::new(fa, fc, ft).seeded(seeded),
                );
                alarm::backfilled(&new, "recovery", "failures=1 via=file-limit", &times, NOW);
                old_backfilled(&old, "recovery", "failures=1 via=file-limit", &times, NOW);
                assert_eq!(
                    new.outcome(),
                    old.outcome(),
                    "seeded={seeded} audit={fa:?} census={fc:?} tx={ft} times={times:?}"
                );
                if new.rows().iter().any(|r| r.starts_with(ACTION)) {
                    crossings += 1;
                } else {
                    under += 1;
                }
            }
        }
    }
    assert!(
        crossings > 5 && under > 50,
        "{crossings} crossings, {under} without"
    );
}

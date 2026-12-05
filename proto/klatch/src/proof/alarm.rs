//! The global alarm on failed proofs (#1310): an audit row and a doctor warning, never a lockout and never a delay.
//!
//! The failure limit counts per terminal (#1274), so a program that opens new terminals gets three free guesses on
//! each. The human decided that the backstop is an alarm only, because any ceiling low enough to matter is again a
//! way for an agent to lock the human out. When the `proof-failed` rows of a rolling 24 hours reach `CEILING`, the
//! proof path writes ONE `proof-failed-many` row: the count, the number of distinct terminals and the window, never
//! a label and never anything typed. `klatch doctor` warns while the count is at or above `CEILING`.
//!
//! The count is read from the audit itself (`PolicyStore::audit_census`), so there is no new table and no policy key
//! an agent could write, and this module is the only code that writes the action. The `proof-failed` row and the
//! check are one write transaction: two processes failing at once cannot both miss the crossing. The row is written
//! when the count after this failure is exactly `CEILING`: later failures make it more and write nothing, and when
//! old failures roll out of the window and the count comes back to `CEILING` the alarm fires again. A success does
//! not reset the count. A census that cannot be read skips the alarm; the failure row is still written, and nothing
//! about what a proof does changes.
//!
//! Why 50: one terminal that never gives up makes about 103 guesses a day (3 free, waits of 30 to 480 seconds, then
//! 900 each), a program with a new terminal per three guesses is limited only by how fast it verifies, and a person
//! mistypes a handful of times a day. See the design item for #1310.

use crate::store::Census;
use crate::store::NewAudit;
use crate::store::areas::PolicyStore;

/// Failed proofs inside the window at which the alarm fires.
pub const CEILING: u64 = 50;
/// The rolling window, in seconds: a failure counts while `now - ts < WINDOW_SECS`.
pub const WINDOW_SECS: i64 = 24 * 3600;
/// The audit action of the alarm row. Written here and nowhere else.
pub const ACTION: &str = "proof-failed-many";
/// The audit action of a failed proof.
pub const FAILED: &str = "proof-failed";
/// The detail of a `proof-failed` row made from the file limit of `recover` and `restore` (#1552): no terminal label.
pub(super) const FILE_LIMIT_DETAIL: &str = "failures=1 via=file-limit";
/// The targets a `proof-failed` row has: the passphrase ("") and the recovery code ("recovery").
const TARGETS: [&str; 2] = ["", "recovery"];

/// The first moment that still counts at `now`.
pub fn since(now: i64) -> i64 {
    now.saturating_sub(WINDOW_SECS - 1)
}

/// Failed proofs in the last 24 hours at `now` and the distinct terminals among them, exact. Counts only. This reads
/// every failure of the window, so it is for readers that hold no write lock (`klatch doctor`, tests); the failure
/// path itself reads at most `CEILING + 1` rows.
pub fn recent<S: PolicyStore + ?Sized>(store: &S, now: i64) -> crate::domain::Result<(u64, u64)> {
    store.audit_census(&query(now, u64::MAX))
}

/// The same, read from the store file with a read-only connection (`klatch doctor`): no write lock is taken. Its
/// cost grows with the failures inside the window, which is at worst what an attacker made, and is spent by a person
/// who asked for a report.
pub fn read_recent(
    db: &std::path::Path,
    key: &crate::keys::Key,
    now: i64,
) -> crate::domain::Result<(u64, u64)> {
    crate::store::SqliteStore::read_audit_census(db, key, &query(now, u64::MAX))
}

/// The census of the window ending at `now`, counting rows stamped up to `until`.
fn query_until(now: i64, cap: u64, until: i64) -> Census<'static> {
    Census {
        action: FAILED,
        targets: &TARGETS,
        since: since(now),
        until,
        cap,
    }
}

/// What a reader sees at `now`: rows stamped after `now` are not counted.
fn query(now: i64, cap: u64) -> Census<'static> {
    query_until(now, cap, now)
}

/// The text of the alarm row's detail.
pub fn detail(failures: u64, terminals: u64) -> String {
    format!("failures={failures} terminals={terminals} window=24h")
}

/// Write the `proof-failed` row of a wrong passphrase (`target` ""), or of a wrong recovery code ("recovery"), and,
/// when this failure brings the count of the window to `CEILING`, the alarm row, in one transaction. Best effort like
/// every audit row: an error loses the row, never changes the proof's answer. A failure is stamped now, so its census
/// has no upper bound: a row stamped a little ahead (a writer whose clock is ahead) still counts toward the line.
pub(super) fn failed<S: PolicyStore + ?Sized>(store: &S, target: &str, text: &str, at: i64) {
    let row = NewAudit::new(FAILED, target, text);
    let done = store.atomically(&mut || {
        store.record_audit(&row, at)?;
        if let Ok((n, terminals)) = store.audit_census(&query_until(at, CEILING + 1, i64::MAX))
            && n == CEILING
        {
            store.record_audit(&NewAudit::new(ACTION, "alarm", &detail(n, terminals)), at)?;
        }
        Ok(())
    });
    if done.is_err() {
        // the transaction rolled back whole: write the failure row alone, as before the alarm existed
        let _ = store.record_audit(&row, at);
    }
}

/// Write the `proof-failed` rows of failures that happened earlier (`times`, each with its own stamp; the settlement
/// of the file limit, #1552) and, when the window ending at `now` goes from below `CEILING` to `CEILING` or more
/// across them, ONE alarm row stamped `now`, in one transaction. The rows are stamped in the past, so a census per
/// row would not see rows stamped after it and the count would jump past the line unnoticed; one census before and
/// one after, both as the doctor reads it at `now`, cannot. Once per crossing like `failed`: a window that was
/// already at the line before writes no second row. Best effort: an error loses the rows or the alarm, never more.
pub(super) fn backfilled<S: PolicyStore + ?Sized>(
    store: &S,
    target: &str,
    text: &str,
    times: &[i64],
    now: i64,
) {
    let job = Backfill {
        target,
        text,
        times,
        now,
    };
    if store.atomically(&mut || job.write(store)).is_err() {
        for at in times {
            let _ = store.record_audit(&NewAudit::new(FAILED, target, text), *at);
        }
    }
}

/// One settlement of earlier failures: the rows to write and the moment the window ends.
struct Backfill<'a> {
    target: &'a str,
    text: &'a str,
    times: &'a [i64],
    now: i64,
}

impl Backfill<'_> {
    /// The census as the doctor reads it at `now`. `times` holds at most CEILING stamps, so a window that starts below
    /// CEILING ends below twice that: exact.
    fn census<S: PolicyStore + ?Sized>(&self, s: &S) -> crate::domain::Result<(u64, u64)> {
        s.audit_census(&query(self.now, 2 * CEILING))
    }

    /// The rows, then the alarm row when the window went from below `CEILING` to `CEILING` or more across them.
    fn write<S: PolicyStore + ?Sized>(&self, s: &S) -> crate::domain::Result<()> {
        let before = self.census(s).map(|c| c.0).ok();
        for at in self.times {
            s.record_audit(&NewAudit::new(FAILED, self.target, self.text), *at)?;
        }
        if let Some((n, terminals)) = self.crossing(s, before) {
            s.record_audit(
                &NewAudit::new(ACTION, "alarm", &detail(n, terminals)),
                self.now,
            )?;
        }
        Ok(())
    }

    /// The count and terminals after the rows, when the window was readable and below `CEILING` before and is at or above
    /// it now. The second census is read only when the first one said "below".
    fn crossing<S: PolicyStore + ?Sized>(&self, s: &S, before: Option<u64>) -> Option<(u64, u64)> {
        before.filter(|b| *b < CEILING)?;
        let (n, terminals) = self.census(s).ok()?;
        (n >= CEILING).then_some((n, terminals))
    }
}

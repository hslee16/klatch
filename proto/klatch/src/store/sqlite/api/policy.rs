//! The SQLite side of the `PolicyStore` area.

use super::super::SqliteStore;
use crate::domain::{AuditRecord, Error, RefusalRecord, Result};
use crate::store::Census;
use crate::store::PolicyStore;
use crate::store::area::{audit_target, is_proof_key, normalize_key};
use crate::store::{NewAudit, NewRefusal};
use crate::store::{SAFETY_RESERVE_ROWS, SAFETY_RESERVE_WINDOW_SECS, counts_toward_breaker};
use rusqlite::{Row, params};

/// The most refusal rows kept in one window (#2255): a flood past it is counted in the audit summary of the minute and
/// never stored, so one unauthenticated client cannot grow the table without bound.
pub(in crate::store::sqlite) const MAX_REFUSAL_ROWS: usize = 1_000;
/// The window of [`MAX_REFUSAL_ROWS`], in seconds.
pub(in crate::store::sqlite) const REFUSAL_WINDOW_SECS: i64 = 60;
/// The most characters of each stored field of a refusal (member, room, operation, rule): a member name is at most 40
/// bytes, so only text that is not a name is cut (#2255).
pub(in crate::store::sqlite) const MAX_REFUSAL_CHARS: usize = 80;

impl SqliteStore {
    /// How many refusal rows that count toward the breaker `member` has in the last [`SAFETY_RESERVE_WINDOW_SECS`] (#2343). The scan is
    /// bounded by the rows of that window, never the whole table: it starts at the newest row older than the window
    /// (found walking back by the primary key, so at most the rows of the window) and reads only the rows after it.
    fn safety_rows_since(&self, member: &str, now: i64) -> Result<usize> {
        let rules = self.rows(
            "SELECT rule,operation FROM refusals WHERE member=?1
               AND id > COALESCE((SELECT id FROM refusals WHERE ts < ?2 ORDER BY id DESC LIMIT 1), 0)",
            params![clip(member), now - SAFETY_RESERVE_WINDOW_SECS],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        Ok(rules
            .iter()
            .filter(|(rule, op)| counts_toward_breaker(rule, op))
            .count())
    }
}

impl PolicyStore for SqliteStore {
    fn record_audit(&self, entry: &NewAudit, now: i64) -> Result<()> {
        let NewAudit {
            action,
            target,
            detail,
        } = *entry;
        // the audited act and the generation rise together, so a copy of the file from before the act reads lower (#2868)
        self.immediate(|| {
            self.exec(
                "INSERT INTO admin_audit(ts,action,target,detail) VALUES(?1,?2,?3,?4)",
                params![now, action, target, detail],
            )?;
            self.bump_generation().map(|_| ())
        })
    }

    fn mark_label_sealed_converting(&self, label: &str, now: i64) -> Result<usize> {
        self.mark_sealed_converting(label, now)
    }

    fn record_audit_bounded(
        &self,
        entry: &NewAudit,
        bound: &crate::store::AuditBound,
        now: i64,
    ) -> Result<bool> {
        self.write_audit_bounded(entry, bound, now)
    }

    fn audit_log(&self, limit: usize) -> Result<Vec<AuditRecord>> {
        self.rows(
            "SELECT ts,action,target,detail FROM admin_audit ORDER BY id DESC LIMIT ?1",
            params![limit as i64],
            audit_from_row,
        )
    }

    fn audit_page(&self, limit: usize, only: Option<&str>) -> Result<crate::store::AuditPage> {
        use crate::store::FORWARDED_IGNORED_ACTION as NOTE;
        let rows = match only {
            Some(action) => self.rows(
                "SELECT ts,action,target,detail FROM admin_audit WHERE action=?2 ORDER BY id DESC LIMIT ?1",
                params![limit as i64, action],
                audit_from_row,
            )?,
            None => self.rows(
                "SELECT ts,action,target,detail FROM admin_audit WHERE action<>?2 ORDER BY id DESC LIMIT ?1",
                params![limit as i64, NOTE],
                audit_from_row,
            )?,
        };
        let hidden = match only {
            Some(_) => 0,
            None => self
                .optional(
                    "SELECT COUNT(*) FROM admin_audit WHERE action=?1",
                    params![NOTE],
                    |r| r.get::<_, i64>(0),
                )?
                .unwrap_or(0)
                .max(0) as u64,
        };
        Ok(crate::store::AuditPage { rows, hidden })
    }

    fn last_audit_ts(&self, action: &str, target: &str, since: i64) -> Result<Option<i64>> {
        self.optional(
            "SELECT MAX(ts) FROM admin_audit WHERE action=?1 AND target=?2 AND ts>=?3",
            params![action, target, since],
            |r| r.get::<_, Option<i64>>(0),
        )
        .map(Option::flatten)
    }

    fn audit_census(&self, q: &Census) -> Result<(u64, u64)> {
        if q.targets.is_empty() || q.cap == 0 {
            return Ok((0, 0));
        }
        self.optional(
            &census_sql(q.targets.len()),
            rusqlite::params_from_iter(census_params(q)),
            census_from_row,
        )
        .map(|c| c.unwrap_or((0, 0)))
    }

    fn policy_get(&self, key: &str) -> Result<Option<String>> {
        self.optional("SELECT value FROM policy WHERE key=?1", params![key], |r| {
            r.get(0)
        })
    }

    fn policy_set(&self, key: &str, value: Option<&str>, now: i64) -> Result<()> {
        if is_proof_key(key) {
            // key name only, never the value; the audit row is kept even though the write is refused
            // at most one row a minute per key and a few per family of other keys, counting rows still queued in an
            // open transaction, so a loop of refused writes cannot fill the audit or the queue (#1588, #1701); what
            // was left out is one summary row for the minute (#1709)
            let nk = normalize_key(key);
            let target = audit_target(&nk);
            if self.refusal_throttled(&nk, &target, now) {
                self.note_throttled(now);
            } else {
                self.audit_refusal("policy-reserved-refused", &target, now);
            }
            // the caller reads the key capped and escaped like the audit target, as typed (case kept)
            let shown = audit_target(key);
            return Err(Error::Refused {
                rule: "admin-passphrase-rows".into(),
                reason: format!(
                    "the policy key {shown} belongs to the admin passphrase and is changed only by `klatch admin` passphrase commands"
                ),
            });
        }
        self.write_policy(key, value, now)
    }

    fn reserved_policy_set(
        &self,
        _cap: &crate::proof::ProofCap,
        key: &str,
        value: Option<&str>,
        now: i64,
    ) -> Result<()> {
        if !is_proof_key(key) {
            return Err(Error::Invalid(format!(
                "{} is not a key of the admin passphrase",
                audit_target(key)
            )));
        }
        self.write_policy(key, value, now)
    }

    fn atomically(&self, act: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        self.immediate(act)
    }

    fn policy_list(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        self.rows(
            "SELECT key,value FROM policy WHERE substr(key,1,length(?1))=?1 ORDER BY key",
            params![prefix],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    fn record_refusal(&self, entry: &NewRefusal, now: i64) -> Result<()> {
        let NewRefusal {
            member,
            room,
            operation,
            rule,
        } = *entry;
        // under the write lock: the look at how many rows the window holds and the insert cannot be separated. The row
        // that is MAX_REFUSAL_ROWS from the newest is older than the window exactly when the window holds fewer than
        // that many (by the primary key, so no scan of the table)
        let kept = self.immediate(|| {
            let kept = self.exec(
                "INSERT INTO refusals(ts,member,room,operation,rule)
                 SELECT ?1,?2,?3,?4,?5
                 WHERE COALESCE((SELECT ts FROM refusals ORDER BY id DESC LIMIT 1 OFFSET ?6), -9223372036854775807) < ?7",
                params![
                    now,
                    clip(member),
                    clip(room),
                    clip(operation),
                    clip(rule),
                    (MAX_REFUSAL_ROWS - 1) as i64,
                    now - REFUSAL_WINDOW_SECS
                ],
            )?;
            // a full window still keeps a safety refusal of a member with fewer than SAFETY_RESERVE_ROWS in the
            // breaker window, so the breaker is never blinded by a flood of other refusals (#2343)
            if kept == 0 && counts_toward_breaker(rule, operation) && self.safety_rows_since(member, now)? < SAFETY_RESERVE_ROWS {
                return self.exec(
                    "INSERT INTO refusals(ts,member,room,operation,rule) VALUES(?1,?2,?3,?4,?5)",
                    params![now, clip(member), clip(room), clip(operation), clip(rule)],
                );
            }
            Ok(kept)
        })?;
        if kept == 0 {
            // counted in the audit summary of the minute, never stored (#2255)
            self.note_throttled(now);
        }
        Ok(())
    }

    fn record_refusal_unless_recent(
        &self,
        entry: &NewRefusal,
        now: i64,
        window_secs: i64,
    ) -> Result<bool> {
        let NewRefusal {
            member,
            room,
            operation,
            rule,
        } = *entry;
        // one statement under the write lock: the look at the recent rows and the insert cannot be separated
        let kept = self.immediate(|| {
            self.exec(
                "INSERT INTO refusals(ts,member,room,operation,rule)
                 SELECT ?1,?2,?3,?4,?5
                 WHERE NOT EXISTS (SELECT 1 FROM refusals WHERE member=?2 AND rule=?5 AND ts>=?6)",
                params![
                    now,
                    clip(member),
                    clip(room),
                    clip(operation),
                    clip(rule),
                    now - window_secs
                ],
            )
        })?;
        Ok(kept > 0)
    }

    fn refusals(&self, limit: usize) -> Result<Vec<RefusalRecord>> {
        self.rows(
            "SELECT ts,member,room,operation,rule FROM refusals ORDER BY id DESC LIMIT ?1",
            params![limit as i64],
            refusal_from_row,
        )
    }

    fn refusals_of(&self, member: &str, limit: usize) -> Result<Vec<RefusalRecord>> {
        self.rows(
            "SELECT ts,member,room,operation,rule FROM refusals WHERE member=?1 ORDER BY id DESC LIMIT ?2",
            params![member, limit as i64],
            refusal_from_row,
        )
    }

    fn refusal_rules_since(&self, member: &str, since: i64) -> Result<Vec<(String, String)>> {
        self.rows(
            "SELECT rule,operation FROM refusals WHERE member=?1 AND ts>=?2 ORDER BY id",
            params![member, since],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }
}

impl SqliteStore {
    fn write_policy(&self, key: &str, value: Option<&str>, now: i64) -> Result<()> {
        match value {
            Some(v) => self.write(
                "INSERT INTO policy(key,value,ts) VALUES(?1,?2,?3)
                 ON CONFLICT(key) DO UPDATE SET value=?2, ts=?3",
                params![key, v, now],
            ),
            None => self.write("DELETE FROM policy WHERE key=?1", params![key]),
        }
    }
}

fn audit_from_row(r: &Row<'_>) -> rusqlite::Result<AuditRecord> {
    Ok(AuditRecord {
        ts: r.get(0)?,
        action: r.get(1)?,
        target: r.get(2)?,
        detail: r.get(3)?,
    })
}

fn refusal_from_row(r: &Row<'_>) -> rusqlite::Result<RefusalRecord> {
    Ok(RefusalRecord {
        ts: r.get(0)?,
        member: r.get(1)?,
        room: r.get(2)?,
        operation: r.get(3)?,
        rule: r.get(4)?,
    })
}

/// The census query (#1310) for `n` targets: `?1` the action, `?2` the first moment that counts, `?3` the cap, `?4`
/// the last moment that counts, `?5` and on the targets. Each target is a range of the `(action, target, ts)` index read for at most `?3` rows, and the
/// union is cut at `?3` too, so no more than `n * cap` rows are touched however large the audit is. The outer query
/// counts them and the distinct `terminal=` labels among them.
pub(in crate::store::sqlite) fn census_sql(n: usize) -> String {
    let each: Vec<String> = (0..n)
        .map(|i| {
            format!(
                "SELECT detail FROM (SELECT detail FROM admin_audit \
                 WHERE action=?1 AND target=?{} AND ts>=?2 AND ts<=?4 LIMIT ?3)",
                5 + i
            )
        })
        .collect();
    format!(
        "SELECT COUNT(*), COUNT(DISTINCT CASE WHEN instr(detail,'terminal=')>0 \
         THEN substr(detail, instr(detail,'terminal=')+9) END) \
         FROM ({} LIMIT ?3)",
        each.join(" UNION ALL ")
    )
}

pub(in crate::store::sqlite) fn census_params(q: &Census) -> Vec<rusqlite::types::Value> {
    use rusqlite::types::Value;
    let mut p = vec![
        Value::Text(q.action.to_string()),
        Value::Integer(q.since),
        Value::Integer(q.cap.min(i64::MAX as u64) as i64),
        Value::Integer(q.until),
    ];
    p.extend(q.targets.iter().map(|t| Value::Text((*t).to_string())));
    p
}

pub(in crate::store::sqlite) fn census_from_row(
    r: &rusqlite::Row<'_>,
) -> rusqlite::Result<(u64, u64)> {
    Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64))
}

/// Rows of refused writes to one family of admin passphrase keys that one minute may hold (#1701). The keys the
/// proof reads (`is_real_key`) are not counted in it and keep their own budget.
const FAMILY_CAP: u64 = 8;

/// The keys the proof module really reads. Each has its own one-row-a-minute budget outside the family cap, so a
/// flood of junk keys cannot hide a refusal of one of them (#1709).
fn is_real_key(key: &str) -> bool {
    [
        crate::proof::VERIFIER_KEY,
        crate::proof::FAILS_KEY,
        crate::proof::WINDOW_KEY,
    ]
    .contains(&key)
}

/// The family of a reserved key: `admin-unlock-*` is one, everything else under `admin-passphrase` the other.
fn family(key: &str) -> &'static str {
    if key.starts_with("admin-unlock-") {
        "admin-unlock-"
    } else {
        "admin-passphrase"
    }
}

impl SqliteStore {
    /// Whether a refusal of `key` at `now` is left unaudited: the key already has a row in the last minute, or it is
    /// not a real key and its family already has `FAMILY_CAP` rows of other keys. Written rows and rows queued in an
    /// open transaction both count; a row stamped after `now` (the clock stepped back) counts for neither, or it
    /// would silence the audit (#1701). `key` is the normalized key (family and real-key tests); `own_target` is
    /// the sanitised form that is stored (#1755), which is what earlier rows are compared with.
    fn refusal_throttled(&self, key: &str, own_target: &str, now: i64) -> bool {
        const ACTION: &str = "policy-reserved-refused";
        let fam = family(key);
        let (mut same, mut in_family) = self
            .optional(
                "SELECT COALESCE(SUM(target=?3),0), COALESCE(SUM(target NOT IN (?6,?7,?8)),0) FROM admin_audit \
                 WHERE action=?1 AND ts BETWEEN ?2 AND ?4 AND substr(target,1,length(?5))=?5",
                params![
                    ACTION,
                    now - 60,
                    own_target,
                    now,
                    fam,
                    crate::proof::VERIFIER_KEY,
                    crate::proof::FAILS_KEY,
                    crate::proof::WINDOW_KEY
                ],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .ok()
            .flatten()
            .unwrap_or((0, 0));
        for (action, target, ts, _) in self.deferred_audit.borrow().iter() {
            if *action == ACTION && (now - 60..=now).contains(ts) && target.starts_with(fam) {
                in_family += i64::from(!is_real_key(target));
                same += i64::from(target == own_target);
            }
        }
        same > 0 || (!is_real_key(key) && in_family as u64 >= FAMILY_CAP)
    }
}

/// `text` cut to [`MAX_REFUSAL_CHARS`] characters, on a character boundary.
fn clip(text: &str) -> &str {
    text.char_indices()
        .nth(MAX_REFUSAL_CHARS)
        .map_or(text, |(at, _)| &text[..at])
}

//! A bounded audit row (#2442): written unless its member and room already have one in the window or the window
//! already holds the total, and counted in a stored row of its minute when left out.

use super::SqliteStore;
use crate::domain::Result;
use crate::store::{AuditBound, NewAudit};
use rusqlite::params;

impl SqliteStore {
    /// One immediate transaction around the two counts, the insert and the count row, so two processes cannot both
    /// find room for the last row. Only rows of `entry.action` that contain `bound.class` count; `bound.same` rows
    /// are looked for on `entry.target` alone. A row stamped after `now` (the clock stepped back) counts for neither
    /// bound, or it would silence the audit (#1701).
    pub(super) fn write_audit_bounded(
        &self,
        entry: &NewAudit,
        bound: &AuditBound,
        now: i64,
    ) -> Result<bool> {
        let NewAudit {
            action,
            target,
            detail,
        } = *entry;
        self.immediate(|| {
            let (total, same) = self
                .optional(
                    "SELECT COUNT(*), COALESCE(SUM(target=?3 AND instr(detail,?5)>0),0) FROM admin_audit \
                     WHERE action=?1 AND ts BETWEEN ?2 AND ?4 AND instr(detail,?6)>0",
                    params![action, now - bound.window_secs, target, now, bound.same, bound.class],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                )?
                .unwrap_or((0, 0));
            if same > 0 || total as u64 >= bound.total {
                let minute = now - now.rem_euclid(60);
                self.write_count_row((bound.summary_action, bound.summary_noun), minute, 1)?;
                return Ok(false);
            }
            self.exec(
                "INSERT INTO admin_audit(ts,action,target,detail) VALUES(?1,?2,?3,?4)",
                params![now, action, target, detail],
            )?;
            Ok(true)
        })
    }
}

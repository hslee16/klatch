//! The stats credentials (#3067) and the one audit row a day of their reads.

use super::SqliteStore;
use crate::domain::Result;
use crate::store::{NewStatsCredential, StatsCredentialRecord};
use rusqlite::params;

const DAY_SECS: i64 = 86_400;

const READ_ACTION: &str = "stats-read";

const COLUMNS: &str =
    "SELECT member,token_hash,rooms,issued,expires,revoked FROM stats_credentials";

fn record(r: &rusqlite::Row) -> rusqlite::Result<StatsCredentialRecord> {
    Ok(StatsCredentialRecord {
        member: r.get(0)?,
        token_hash: r.get(1)?,
        rooms: r
            .get::<_, String>(2)?
            .split(',')
            .map(String::from)
            .collect(),
        issued: r.get(3)?,
        expires: r.get(4)?,
        revoked: r.get::<_, i64>(5)? != 0,
    })
}

impl SqliteStore {
    pub(super) fn do_issue_stats_credential(&self, c: &NewStatsCredential, now: i64) -> Result<()> {
        self.immediate(|| {
            let live = self.optional(
                "SELECT 1 FROM stats_credentials WHERE member=?1 AND revoked=0 AND expires>?2",
                params![c.member, now],
                |r| r.get::<_, i64>(0),
            )?;
            if live.is_some() {
                return Err(crate::domain::Error::Invalid(
                    "that name holds a live stats credential; revoke it first".into(),
                ));
            }
            // a room name holds no comma (`valid_name`)
            self.exec(
                "INSERT OR REPLACE INTO stats_credentials(member,token_hash,rooms,issued,expires,revoked) \
                 VALUES(?1,?2,?3,?4,?5,0)",
                params![
                    c.member,
                    c.token_hash,
                    c.rooms.join(","),
                    now,
                    now + c.ttl
                ],
            )?;
            Ok(())
        })
    }

    pub(super) fn do_stats_credential(
        &self,
        member: &str,
    ) -> Result<Option<StatsCredentialRecord>> {
        self.optional(
            &format!("{COLUMNS} WHERE member=?1"),
            params![member],
            record,
        )
    }

    pub(super) fn do_stats_credentials(&self) -> Result<Vec<StatsCredentialRecord>> {
        self.rows(&format!("{COLUMNS} ORDER BY member"), params![], record)
    }

    /// One row a credential a UTC day: `reads=N last=SECONDS`, rewritten by each further read.
    pub(super) fn do_note_stats_read(&self, member: &str, now: i64) -> Result<()> {
        let day = now - now.rem_euclid(DAY_SECS);
        self.immediate(|| {
            let row = self.optional(
                "SELECT id,detail FROM admin_audit WHERE action=?1 AND target=?2 AND ts>=?3 AND ts<?4",
                params![READ_ACTION, member, day, day + DAY_SECS],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )?;
            match row {
                Some((id, detail)) => {
                    let reads = detail
                        .strip_prefix("reads=")
                        .and_then(|d| d.split(' ').next())
                        .and_then(|n| n.parse::<i64>().ok())
                        .unwrap_or(0);
                    self.exec(
                        "UPDATE admin_audit SET detail=?2 WHERE id=?1",
                        params![id, format!("reads={} last={now}", reads + 1)],
                    )?;
                }
                None => {
                    self.exec(
                        "INSERT INTO admin_audit(ts,action,target,detail) VALUES(?1,?2,?3,?4)",
                        params![now, READ_ACTION, member, format!("reads=1 last={now}")],
                    )?;
                    self.bump_generation()?;
                }
            }
            Ok(())
        })
    }
}

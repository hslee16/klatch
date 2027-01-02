//! The SQLite side of the `AskStore` area.

use super::super::SqliteStore;
use crate::domain::{AskRoom, OpenAsk, Result};
use crate::store::Seat;
use crate::store::{AskReports, AskStore};
use rusqlite::params;

/// A row of name, members, newest join and newest message time.
fn ask_room(r: &rusqlite::Row<'_>) -> rusqlite::Result<AskRoom> {
    let seen: i64 = r.get(2)?;
    let said: i64 = r.get(3)?;
    Ok(AskRoom {
        name: r.get(0)?,
        members: r.get::<_, i64>(1)? as usize,
        last_activity: seen.max(said),
    })
}

/// A list bound as one parameter, read with `json_each`.
fn json_list<T: serde::Serialize>(items: &[T]) -> String {
    serde_json::json!(items).to_string()
}

impl AskStore for SqliteStore {
    fn rooms_with_prefix(&self, prefix: &str) -> Result<Vec<AskRoom>> {
        self.rows(
            "SELECT m.room, COUNT(DISTINCT m.name), MAX(m.joined),
                        COALESCE((SELECT MAX(x.ts) FROM messages x WHERE x.room=m.room), 0)
                 FROM members m WHERE substr(m.room,1,?2)=?1 GROUP BY m.room ORDER BY m.room",
            params![prefix, prefix.chars().count() as i64],
            ask_room,
        )
    }

    fn rooms_named(&self, names: &[String]) -> Result<Vec<AskRoom>> {
        self.rows(
            "SELECT m.room, COUNT(DISTINCT m.name), MAX(m.joined),
                        COALESCE((SELECT MAX(x.ts) FROM messages x WHERE x.room=m.room), 0)
                 FROM members m WHERE m.room IN (SELECT value FROM json_each(?1)) GROUP BY m.room ORDER BY m.room",
            params![json_list(names)],
            ask_room,
        )
    }

    fn set_ask_scope(&self, room: &str, seq: i64, scope: &str) -> Result<()> {
        self.exec(
            "INSERT INTO ask_scopes(room,seq,scope) VALUES(?1,?2,?3) \
             ON CONFLICT(room,seq) DO UPDATE SET scope=excluded.scope",
            params![room, seq, scope],
        )
        .map(|_| ())
    }

    fn ask_scopes(&self, room: &str, seqs: &[i64]) -> Result<Vec<(i64, String)>> {
        self.rows(
            "SELECT seq,scope FROM ask_scopes WHERE room=?1 AND seq IN (SELECT value FROM json_each(?2)) ORDER BY seq",
            params![room, json_list(seqs)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    fn set_ask_refs(&self, room: &str, seq: i64, refs: &[crate::domain::AskRef]) -> Result<()> {
        self.immediate(|| {
            self.exec(
                "DELETE FROM ask_refs WHERE room=?1 AND seq=?2",
                params![room, seq],
            )?;
            for (pos, r) in refs.iter().enumerate() {
                self.exec(
                    "INSERT INTO ask_refs(room,seq,pos,kind,value,label,snippet) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![room, seq, pos as i64, r.kind, r.value, r.label, r.snippet],
                )?;
            }
            Ok(())
        })
    }

    fn ask_refs(&self, room: &str, seqs: &[i64]) -> Result<Vec<(i64, Vec<crate::domain::AskRef>)>> {
        let rows = self.rows(
            "SELECT seq,kind,value,label,snippet FROM ask_refs \
             WHERE room=?1 AND seq IN (SELECT value FROM json_each(?2)) ORDER BY seq,pos",
            params![room, json_list(seqs)],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    crate::domain::AskRef {
                        kind: r.get(1)?,
                        value: r.get(2)?,
                        label: r.get(3)?,
                        snippet: r.get(4)?,
                    },
                ))
            },
        )?;
        let mut out: Vec<(i64, Vec<crate::domain::AskRef>)> = Vec::new();
        for (seq, r) in rows {
            match out.last_mut() {
                Some((last, refs)) if *last == seq => refs.push(r),
                _ => out.push((seq, vec![r])),
            }
        }
        Ok(out)
    }

    fn lapsed_asks(&self, room: &str, member: &str, now: i64) -> Result<Vec<(OpenAsk, String)>> {
        let at = Seat::new(room, member);
        self.record_when_due(
            || self.lapse_due(at, &self.open_asks(room, now)?, now),
            || self.report_lapsed(at, &self.open_asks(room, now)?, now),
        )
    }

    /// Kept with `stale_asks`' reports: that table holds (room, member, ask) once. The two cannot meet, since a
    /// stale report is about the member's own ask and this one is about another member's.
    fn first_exit_notices(&self, at: Seat, asks: &[i64]) -> Result<Vec<i64>> {
        let Seat { room, member } = at;
        self.immediate(|| {
            let mut news = Vec::new();
            for seq in asks {
                let sql = "INSERT OR IGNORE INTO asks_reported(room,member,seq) VALUES(?1,?2,?3)";
                if self.exec(sql, params![room, member, seq])? == 1 {
                    news.push(*seq);
                }
            }
            Ok(news)
        })
    }

    fn stale_asks(&self, at: Seat, now: i64, after: i64) -> Result<Vec<OpenAsk>> {
        self.record_when_due(
            || self.stale_due(at, &self.open_asks(at.room, now)?, (now, after)),
            || self.report_stale(at, &self.open_asks(at.room, now)?, (now, after)),
        )
    }

    fn escalated_asks(&self, room: &str, member: &str, now: i64) -> Result<Vec<OpenAsk>> {
        let at = Seat::new(room, member);
        self.record_when_due(
            || self.escalation_due(at, &self.open_asks(room, now)?),
            || self.report_escalated(at, &self.open_asks(room, now)?),
        )
    }

    fn ask_reports(&self, at: Seat, now: i64, stale_after: i64) -> Result<AskReports> {
        let open = self.open_asks(at.room, now)?;
        self.ask_reports_over(at, now, stale_after, &open)
    }

    fn ask_reports_over(
        &self,
        at: Seat,
        now: i64,
        stale_after: i64,
        seen: &[OpenAsk],
    ) -> Result<AskReports> {
        self.record_when_due(
            || {
                Ok(self.stale_due(at, seen, (now, stale_after))?
                    || self.escalation_due(at, seen)?
                    || self.lapse_due(at, seen, now)?)
            },
            || {
                let open = self.open_asks(at.room, now)?;
                Ok(AskReports {
                    stale: self.report_stale(at, &open, (now, stale_after))?,
                    escalated: self.report_escalated(at, &open)?,
                    lapsed: self.report_lapsed(at, &open, now)?,
                })
            },
        )
    }

    fn route_ask(
        &self,
        room: &str,
        seq: i64,
        to: &[(String, crate::domain::RouteKind)],
        now: i64,
    ) -> Result<bool> {
        self.do_route_ask(room, seq, to, now)
    }

    fn add_ask_routes(
        &self,
        room: &str,
        seq: i64,
        to: &[(String, crate::domain::RouteKind)],
        now: i64,
    ) -> Result<()> {
        self.immediate(|| self.insert_routes(room, seq, to, now))
    }

    fn ask_routes(&self, room: &str) -> Result<Vec<crate::domain::AskRoute>> {
        self.do_ask_routes(room, None)
    }

    fn open_ask_routes(&self, room: &str, member: &str) -> Result<Vec<crate::domain::AskRoute>> {
        self.do_ask_routes(room, Some(member))
    }

    fn open_route_events(&self, room: &str) -> Result<Vec<(i64, String, i64)>> {
        self.rows(
            "SELECT seq,outcome,ts FROM ask_route_events e WHERE room=?1 AND NOT EXISTS(SELECT 1 FROM settled_words s WHERE s.room=e.room AND s.seq=e.seq AND s.ask=e.seq) ORDER BY seq,ts,outcome",
            params![room],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    }

    fn note_route_outcome(
        &self,
        room: &str,
        seq: i64,
        outcome: &str,
        n: i64,
        now: i64,
    ) -> Result<bool> {
        self.do_note_route_outcome(room, seq, outcome, n, now)
    }

    fn route_outcomes(&self, room: &str, seq: i64) -> Result<Vec<String>> {
        self.rows(
            "SELECT outcome FROM ask_route_events WHERE room=?1 AND seq=?2 ORDER BY ts, outcome",
            params![room, seq],
            |r| r.get(0),
        )
    }

    fn untold_routes(&self, room: &str, member: &str, bit: i64) -> Result<Vec<i64>> {
        self.rows(
            "SELECT seq FROM ask_routes WHERE room=?1 AND member=?2 AND kind='coordinator' AND (told & ?3)=0 ORDER BY seq",
            params![room, member, bit],
            |r| r.get(0),
        )
    }

    fn mark_told(&self, room: &str, member: &str, seqs: &[i64], bit: i64) -> Result<bool> {
        self.immediate(|| {
            let mut first = 0;
            for seq in seqs {
                first += self.exec(
                    "UPDATE ask_routes SET told = told | ?4 WHERE room=?1 AND member=?2 AND seq=?3 AND told & ?4 = 0",
                    params![room, member, seq, bit],
                )?;
            }
            Ok(first > 0)
        })
    }

    fn route_events(&self, room: &str) -> Result<Vec<(i64, String, i64)>> {
        self.rows(
            "SELECT seq,outcome,ts FROM ask_route_events WHERE room=?1 ORDER BY seq,ts,outcome",
            params![room],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    }
}

//! The mentions of the usage report (#3058): how many `@name`s of a room's member another member wrote, and how many of
//! those the member named posted after. Read for one room only. A body with an `@` outside sealed labels is matched and
//! dropped; two counts leave this module.

use super::{LIVE, has, rows};
use crate::domain::{MentionCounts, Result, StatsOptions, mentions};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

pub(super) fn count(
    conn: &Connection,
    o: &StatsOptions,
    sealed: &HashSet<String>,
) -> Result<MentionCounts> {
    let mut found = MentionCounts::default();
    if o.room.is_none() || !has(conn, "members")? {
        return Ok(found);
    }
    let members: Vec<String> = rows(
        conn,
        "SELECT name FROM members WHERE room=?1 AND ?2>=0",
        o,
        |r| r.get(0),
    )?;
    let last: HashMap<String, i64> = rows(
        conn,
        &format!("SELECT COALESCE(sender,''),MAX(seq) FROM messages WHERE {LIVE} GROUP BY sender"),
        o,
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?
    .into_iter()
    .collect();
    let written: Vec<(i64, String, String, String)> = rows(
        conn,
        &format!(
            "SELECT seq,COALESCE(sender,''),label,body FROM messages WHERE {LIVE} AND body LIKE '%@%'"
        ),
        o,
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            ))
        },
    )?;
    for (seq, sender, label, body) in written {
        if sealed.contains(&label) {
            continue;
        }
        for name in members.iter().filter(|m| **m != sender) {
            if mentions(&body, name) {
                found.made += 1;
                found.replied += i64::from(last.get(name).is_some_and(|l| *l > seq));
            }
        }
    }
    Ok(found)
}

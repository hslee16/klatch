//! Migration steps 20 to 39.

use super::*;

pub(in crate::store::sqlite) const CREDENTIALS_TABLE: &str = "CREATE TABLE IF NOT EXISTS credentials(member TEXT PRIMARY KEY, token_hash BLOB NOT NULL, clearance TEXT NOT NULL, parent TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0);";

/// Version 20 to 21: an optional kind and payload on a message, a typed handoff (#123).
pub(in crate::store::sqlite) fn migrate_v20(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE messages ADD COLUMN kind TEXT; ALTER TABLE messages ADD COLUMN payload TEXT;",
    )
    .map_err(be)
}

/// Version 21 to 22: the work item a claim is anchored to (#125).
pub(in crate::store::sqlite) fn migrate_v21(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE claims ADD COLUMN anchor TEXT NOT NULL DEFAULT '';")
        .map_err(be)
}

/// Version 22 to 23: the review queue (#48). Pointers to messages, never text.
pub(in crate::store::sqlite) fn migrate_v22(conn: &Connection) -> Result<()> {
    conn.execute_batch(REVIEW_TABLE).map_err(be)
}

pub(in crate::store::sqlite) const REVIEW_TABLE: &str = "CREATE TABLE IF NOT EXISTS review_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, seq INTEGER NOT NULL, to_label TEXT NOT NULL, reason TEXT NOT NULL, ts INTEGER NOT NULL, verdict TEXT, detail TEXT, resolved INTEGER);";

/// Version 23 to 24: a queued item can be a crossing (#497): where it goes, who asked, the redacted text a verdict
/// supplied, and whether the verdict has been applied. Plain columns, so an old row reads as a non-crossing item.
pub(in crate::store::sqlite) fn migrate_v23(conn: &Connection) -> Result<()> {
    for col in ["to_room", "requester", "redacted", "applied"] {
        if !has_column(conn, "review_queue", col)? {
            conn.execute_batch(&format!(
                "ALTER TABLE review_queue ADD COLUMN {col} TEXT NOT NULL DEFAULT '';"
            ))
            .map_err(be)?;
        }
    }
    Ok(())
}

/// Version 24 to 25: parked members (#305), one row per member: why, since when, and the return time.
pub(in crate::store::sqlite) fn migrate_v24(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_parked(member TEXT PRIMARY KEY, why TEXT NOT NULL, since INTEGER NOT NULL, back_by INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 25 to 26: the ttl a claim was made with (#494), so activity can renew it to its own ttl. An existing claim
/// gets 0, which means unknown and is never renewed.
pub(in crate::store::sqlite) fn migrate_v25(conn: &Connection) -> Result<()> {
    if !has_column(conn, "claims", "ttl")? {
        conn.execute_batch("ALTER TABLE claims ADD COLUMN ttl INTEGER NOT NULL DEFAULT 0;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 26 to 27: the permission mode each member's session last reported in a hook input (#553), so `klatch
/// doctor` can say a bypassing member's socket nudge is held. A member that has not reported has no row.
pub(in crate::store::sqlite) fn migrate_v26(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_mode(member TEXT PRIMARY KEY, mode TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 27 to 28: when a claim was first held and the last age milestone its owner was told about (#547). An
/// existing claim gets 0, which means unknown and is never reported.
pub(in crate::store::sqlite) fn migrate_v27(conn: &Connection) -> Result<()> {
    for (column, sql) in [
        (
            "since",
            "ALTER TABLE claims ADD COLUMN since INTEGER NOT NULL DEFAULT 0;",
        ),
        (
            "age_noted",
            "ALTER TABLE claims ADD COLUMN age_noted INTEGER NOT NULL DEFAULT 0;",
        ),
    ] {
        if !has_column(conn, "claims", column)? {
            conn.execute_batch(sql).map_err(be)?;
        }
    }
    Ok(())
}

/// Version 28 to 29: a wait that a claim being taken turned into a cycle is marked, so its member is told once (#648).
/// An existing wait gets 0, nothing to tell.
pub(in crate::store::sqlite) fn migrate_v28(conn: &Connection) -> Result<()> {
    if !has_column(conn, "claim_waits", "told")? {
        conn.execute_batch("ALTER TABLE claim_waits ADD COLUMN told INTEGER NOT NULL DEFAULT 0;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 29 to 30: the attributes klatch observed for each member (#181): its stable member id, the repository id
/// derived from the git common directory, and the working directory. An existing member has no row until it next acts.
pub(in crate::store::sqlite) fn migrate_v29(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_attrs(member TEXT PRIMARY KEY, member_id TEXT NOT NULL, repository TEXT NOT NULL, directory TEXT NOT NULL, ts INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS member_attrs_repository ON member_attrs(repository);",
    )
    .map_err(be)
}

/// Version 30 to 31: a credential renews on use (#161). `idle` is the timeout each use pushes the expiry out by and
/// `cap` the moment renewal never passes. An existing credential gets 0 for both, which means it is never renewed and
/// lapses at its own expiry.
pub(in crate::store::sqlite) fn migrate_v30(conn: &Connection) -> Result<()> {
    for column in ["idle", "cap"] {
        if !has_column(conn, "credentials", column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE credentials ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0;"
            ))
            .map_err(be)?;
        }
    }
    Ok(())
}

/// Version 31 to 32: when a member's status was set (#260), so the board can show its age. A status set before this
/// has 0, which means the age is unknown and none is shown.
pub(in crate::store::sqlite) fn migrate_v31(conn: &Connection) -> Result<()> {
    if !has_column(conn, "members", "status_ts")? {
        conn.execute_batch("ALTER TABLE members ADD COLUMN status_ts INTEGER NOT NULL DEFAULT 0;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 32 to 33: an index on who posted and when (#637), so the per-member rate limit counts a member's recent
/// posts by searching it instead of scanning every message.
pub(in crate::store::sqlite) fn migrate_v32(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE INDEX IF NOT EXISTS messages_sender_ts ON messages(sender, ts);")
        .map_err(be)
}

/// Version 33 to 34: how much of a crossing the requester has been told (#679): 0 nothing, 1 that it waits, 2 the
/// outcome. A row that already has an outcome starts at 2 so an upgrade does not repeat old news.
pub(in crate::store::sqlite) fn migrate_v33(conn: &Connection) -> Result<()> {
    if !has_column(conn, "review_queue", "told")? {
        conn.execute_batch(
            "ALTER TABLE review_queue ADD COLUMN told INTEGER NOT NULL DEFAULT 0; \
             UPDATE review_queue SET told=2 WHERE verdict='deny' OR applied<>'';",
        )
        .map_err(be)?;
    }
    Ok(())
}

/// Version 34 to 35: an index for the newest audit entry of one action on one target (#1018). `last_audit_ts` filters
/// by action and target and takes the largest ts, so with ts last it is answered from the index alone.
pub(in crate::store::sqlite) fn migrate_v34(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS admin_audit_action_target_ts ON admin_audit(action, target, ts);",
    )
    .map_err(be)
}

/// Version 35 to 36: the record behind the `possible_overwrite` stuck event (#909). A row with an empty path marks a
/// member that was a party to a claim deadlock at `ts`; a row with a path is a claim that member released inside the
/// window after such a mark, and `taker` names the other member that then took an overlapping path (empty until then).
/// Names, paths and times only, never text; rows older than the window are deleted.
pub(in crate::store::sqlite) fn migrate_v35(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS claim_yields(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL DEFAULT '', ts INTEGER NOT NULL, taker TEXT NOT NULL DEFAULT '', PRIMARY KEY(room,member,path));",
    )
    .map_err(be)
}

/// Version 36 to 37: the scope an asker declares on an ask (#1171), one row per ask that has one. An ask with no row
/// has no declared scope, so every existing ask and every ask from an old client reads as before. Scope words only,
/// never text.
pub(in crate::store::sqlite) fn migrate_v36(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ask_scopes(room TEXT NOT NULL, seq INTEGER NOT NULL, scope TEXT NOT NULL, PRIMARY KEY(room,seq));",
    )
    .map_err(be)
}

/// Version 37 to 38: the references an asker attaches to an ask (#1318), one row per ref in the order given. An ask with
/// no rows carries none, so every existing ask and every ask from an old client reads as before. Data only: klatch
/// never fetches or resolves what a ref points at.
pub(in crate::store::sqlite) fn migrate_v37(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ask_refs(room TEXT NOT NULL, seq INTEGER NOT NULL, pos INTEGER NOT NULL, kind TEXT NOT NULL, value TEXT NOT NULL, label TEXT, snippet TEXT, PRIMARY KEY(room,seq,pos));",
    )
    .map_err(be)
}

/// Version 38 to 39: the record of claim events (#1386), so conflicts, releases, expiries and hold times are countable.
/// `claim_events` holds one small row per event: the moment, the room, the event word, the claim class (`file`,
/// `ticket`, `ask`, `other`), a reason word from a fixed vocabulary, the seconds the claim was held and, for a grant
/// that ended a refusal, the seconds waited. It never holds a claim name, a member, a reason or a note.
/// `claim_conflicts_open` is the working state that lets a later grant be matched to the refusal it ends (a refused
/// member's wait window is only two minutes, a handled conflict can take hours); it holds the claim name like the
/// claims table does and is never read by the report. Existing stores start with no history.
pub(in crate::store::sqlite) fn migrate_v38(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS claim_events(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, room TEXT NOT NULL, event TEXT NOT NULL, class TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', held INTEGER NOT NULL DEFAULT 0, waited INTEGER);
         CREATE INDEX IF NOT EXISTS claim_events_ts ON claim_events(ts);
         CREATE TABLE IF NOT EXISTS claim_conflicts_open(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL, first_ts INTEGER NOT NULL, PRIMARY KEY(room,member,path));",
    )
    .map_err(be)
}

/// Version 39 to 40: the bytes each hook event has put into a member's context (#1406). `total_bytes` and `max_bytes` are
/// all-time counts per member and event (the report reads them), `since_start` is what was injected since the member's
/// latest `SessionStart` (the session budget reads it). Sizes only, never content. Rows written before this keep their
/// run counts and start at zero bytes: what an old run printed was never added up.
pub(in crate::store::sqlite) fn migrate_v39(conn: &Connection) -> Result<()> {
    // a database a fresh schema made (and then marked older, as the tests do) already has the columns
    for column in ["total_bytes", "max_bytes", "since_start"] {
        let has: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('hook_runs') WHERE name=?1",
                params![column],
                |r| r.get(0),
            )
            .map_err(be)?;
        if has == 0 {
            conn.execute_batch(&format!(
                "ALTER TABLE hook_runs ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0;"
            ))
            .map_err(be)?;
        }
    }
    Ok(())
}

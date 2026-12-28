//! Migration steps 0 to 19.

use super::*;

/// Bring a version 0 database (the prototype schema) up to version 1 in place, keeping messages,
/// cursors and claims.
pub(in crate::store::sqlite) fn migrate_v0(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE messages ADD COLUMN tenant TEXT NOT NULL DEFAULT 'local';
         ALTER TABLE messages ADD COLUMN seq INTEGER;
         ALTER TABLE messages ADD COLUMN mid TEXT;
         ALTER TABLE messages ADD COLUMN member TEXT;
         UPDATE messages SET member = sender;
         UPDATE messages SET seq = (SELECT COUNT(*) FROM messages m2 WHERE m2.room = messages.room AND m2.id <= messages.id);
         ALTER TABLE members ADD COLUMN tenant TEXT NOT NULL DEFAULT 'local';
         ALTER TABLE members ADD COLUMN last_seq INTEGER DEFAULT 0;
         UPDATE members SET last_seq = (SELECT COUNT(*) FROM messages WHERE messages.room = members.room AND messages.id <= members.last_id);
         ALTER TABLE claims ADD COLUMN tenant TEXT NOT NULL DEFAULT 'local';
         ALTER TABLE claims ADD COLUMN member TEXT;
         UPDATE claims SET member = owner;",
    )
    .map_err(be)?;
    let rows: Vec<(i64, i64)> = {
        let mut st = conn
            .prepare("SELECT id, ts FROM messages ORDER BY id")
            .map_err(be)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(be)?
            .collect::<std::result::Result<_, _>>()
            .map_err(be)?
    };
    for (id, ts) in rows {
        conn.execute(
            "UPDATE messages SET mid = ?1 WHERE id = ?2",
            params![new_id((ts.max(0) as u64) * 1000), id],
        )
        .map_err(be)?;
    }
    conn.execute_batch(
        "CREATE UNIQUE INDEX messages_room_seq ON messages(room, seq);
         CREATE UNIQUE INDEX messages_mid ON messages(mid);",
    )
    .map_err(be)?;
    Ok(())
}

/// Version 1 to 2: messages record whether the sender was proven and the label they were posted under.
/// History written before this is reported as unattributed and public, which is the truthful reading
/// because nothing recorded otherwise.
pub(in crate::store::sqlite) fn migrate_v1(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE messages ADD COLUMN attribution TEXT NOT NULL DEFAULT 'unattributed';
         ALTER TABLE messages ADD COLUMN label TEXT NOT NULL DEFAULT 'public';",
    )
    .map_err(be)
}

/// Version 2 to 3: what each member has been shown of other members' claims, so a hook reports only what
/// changed. Nothing to backfill: a member that has seen nothing is shown every claim once.
pub(in crate::store::sqlite) fn migrate_v2(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE claims_seen(room TEXT NOT NULL, member TEXT NOT NULL, owner TEXT NOT NULL, path TEXT NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,member,owner,path));",
    )
    .map_err(be)
}

/// Version 3 to 4: how far a hook has shown each member's messages, apart from how far the member has read.
/// Existing members start at 0, which the hook treats as "no further than the read cursor".
pub(in crate::store::sqlite) fn migrate_v3(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN hook_seq INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 4 to 5: how far a `wait` has looked at each member's room, apart from the read cursor, so a filtered
/// wait does not wake again for a message it already skipped or returned while the message stays unread.
pub(in crate::store::sqlite) fn migrate_v4(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN wait_seq INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 5 to 6: which stale asks were already reported to their asker, so each is reported once.
pub(in crate::store::sqlite) fn migrate_v5(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE asks_reported(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,seq));",
    )
    .map_err(be)
}

/// Version 6 to 7: the status a member sets for itself in a room (`done`, `busy`, ...), shown by `who` and the board.
pub(in crate::store::sqlite) fn migrate_v6(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN status TEXT;")
        .map_err(be)
}

/// Version 7 to 8: which asks were already reported to their asker as undoable by anyone here, so each is told once.
pub(in crate::store::sqlite) fn migrate_v7(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE asks_escalated(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,seq));",
    )
    .map_err(be)
}

/// Version 8 to 9: the latest run of each hook event per member (time, count, size printed), so a user can see
/// the hooks are alive without asking the session. Never any content.
pub(in crate::store::sqlite) fn migrate_v8(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE hook_runs(member TEXT NOT NULL, event TEXT NOT NULL, last_ts INTEGER NOT NULL, runs INTEGER NOT NULL, last_bytes INTEGER NOT NULL, PRIMARY KEY(member,event));",
    )
    .map_err(be)
}

/// Version 9 to 10: the claims members recently tried and could not take, so a conflict that closes a cycle of
/// waits can be named a deadlock. Short lived, never any content.
pub(in crate::store::sqlite) fn migrate_v9(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE claim_waits(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(room,member,path));",
    )
    .map_err(be)
}

/// Version 10 to 11: which member each harness session is, so a hook that runs after the harness dropped its own
/// record (the SessionEnd hook) can still find its member. A session id and a member name only.
pub(in crate::store::sqlite) fn migrate_v10(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE sessions(session_id TEXT PRIMARY KEY, member TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 11 to 12: the scope a claim lives in and the scope a member works in (DESIGN section 27), so two
/// repositories, or two bots, can claim the same path without colliding. Existing claims keep the empty scope.
pub(in crate::store::sqlite) fn migrate_v11(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE claims ADD COLUMN scope TEXT NOT NULL DEFAULT '';
         ALTER TABLE claim_waits ADD COLUMN scope TEXT NOT NULL DEFAULT '';
         CREATE TABLE member_scope(member TEXT PRIMARY KEY, scope TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 12 to 13: the last lease taken on each ask, and which lapses were already reported to the asker, so a
/// helper that failed or vanished after claiming an ask can be told to the asker once (DESIGN section 28).
pub(in crate::store::sqlite) fn migrate_v12(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE ask_leases(room TEXT NOT NULL, seq INTEGER NOT NULL, owner TEXT NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,seq));
         CREATE TABLE asks_lapse_reported(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,member,seq,expires));",
    )
    .map_err(be)
}

pub(in crate::store::sqlite) fn migrate_v13(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE claim_notes(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, note TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(room,path));",
    )
    .map_err(be)
}

pub(in crate::store::sqlite) fn migrate_v14(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE room_state(room TEXT PRIMARY KEY, state TEXT NOT NULL, ts INTEGER NOT NULL);
         CREATE TABLE member_blocks(room TEXT NOT NULL, member TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(room,member));
         CREATE TABLE admin_audit(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, action TEXT NOT NULL, target TEXT NOT NULL, detail TEXT NOT NULL);",
    )
    .map_err(be)
}

/// Version 15 to 16: whether a member muted a room (ticket #20).
pub(in crate::store::sqlite) fn migrate_v15(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 16 to 17: which member's session started a member's (ticket #24).
pub(in crate::store::sqlite) fn migrate_v16(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE member_parent(member TEXT PRIMARY KEY, parent TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 17 to 18: the administrator's policy and the record of refused calls (epic #9).
pub(in crate::store::sqlite) fn migrate_v17(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE policy(key TEXT PRIMARY KEY, value TEXT NOT NULL, ts INTEGER NOT NULL);
         CREATE TABLE refusals(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, member TEXT NOT NULL, room TEXT NOT NULL, operation TEXT NOT NULL, rule TEXT NOT NULL);",
    )
    .map_err(be)
}

/// Version 18 to 19: a wake position of its own, so a watcher's pointer does not hide a message from a `wait` (#357).
pub(in crate::store::sqlite) fn migrate_v18(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN wake_seq INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 19 to 20: the registry of issued credentials (#121).
pub(in crate::store::sqlite) fn migrate_v19(conn: &Connection) -> Result<()> {
    conn.execute_batch(CREDENTIALS_TABLE).map_err(be)
}

//! The SQLite schema and its migrations: `SCHEMA` for a fresh database and one `migrate_vN` step per version, run in
//! order by `migrate` inside the write lock that `SqliteStore::init` holds.

use super::be;
use crate::domain::Result;
use crate::store::ids::new_id;
use rusqlite::{Connection, params};

/// The store schema version: the number of migrations, so adding a step is the only edit that moves it (#1070).
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// A member's post times since a moment: the per-member rate limit (#187) runs it on every post, so it must be an
/// index search (`messages_sender_ts`, #637), not a scan of the table.
pub(super) const POSTS_SINCE_SQL: &str =
    "SELECT ts FROM messages WHERE sender=?1 AND ts>=?2 ORDER BY ts";

pub(super) const SCHEMA: &str = "CREATE TABLE members(tenant TEXT NOT NULL DEFAULT 'local', room TEXT, name TEXT, joined INTEGER, last_seen INTEGER, last_seq INTEGER DEFAULT 0, hook_seq INTEGER NOT NULL DEFAULT 0, wait_seq INTEGER NOT NULL DEFAULT 0, wake_seq INTEGER NOT NULL DEFAULT 0, status TEXT, status_ts INTEGER NOT NULL DEFAULT 0, muted INTEGER NOT NULL DEFAULT 0, done_ts INTEGER NOT NULL DEFAULT 0, notes_fp INTEGER NOT NULL DEFAULT 0, refused_fp INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,name));
 CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT, tenant TEXT NOT NULL DEFAULT 'local', room TEXT NOT NULL, seq INTEGER NOT NULL, mid TEXT NOT NULL, sender TEXT, member TEXT, body TEXT, ts INTEGER, attribution TEXT NOT NULL DEFAULT 'unattributed', label TEXT NOT NULL DEFAULT 'public', kind TEXT, payload TEXT);
 CREATE UNIQUE INDEX messages_room_seq ON messages(room, seq);
 CREATE UNIQUE INDEX messages_mid ON messages(mid);
 CREATE INDEX messages_sender_ts ON messages(sender, ts);
 CREATE TABLE claims(id INTEGER PRIMARY KEY AUTOINCREMENT, tenant TEXT NOT NULL DEFAULT 'local', room TEXT, path TEXT, owner TEXT, member TEXT, reason TEXT, expires INTEGER, scope TEXT NOT NULL DEFAULT '', anchor TEXT NOT NULL DEFAULT '', ttl INTEGER NOT NULL DEFAULT 0, since INTEGER NOT NULL DEFAULT 0, age_noted INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE claims_seen(room TEXT NOT NULL, member TEXT NOT NULL, owner TEXT NOT NULL, path TEXT NOT NULL, expires INTEGER NOT NULL, claim INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,member,owner,path));
 CREATE TABLE asks_reported(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,seq));
 CREATE TABLE asks_escalated(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,seq));
 CREATE TABLE hook_runs(member TEXT NOT NULL, event TEXT NOT NULL, last_ts INTEGER NOT NULL, runs INTEGER NOT NULL, last_bytes INTEGER NOT NULL, total_bytes INTEGER NOT NULL DEFAULT 0, max_bytes INTEGER NOT NULL DEFAULT 0, since_start INTEGER NOT NULL DEFAULT 0, in_turn_secs INTEGER NOT NULL DEFAULT 0, between_secs INTEGER NOT NULL DEFAULT 0, latest INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(member,event));
 CREATE TABLE claim_waits(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL, ts INTEGER NOT NULL, scope TEXT NOT NULL DEFAULT '', told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,member,path));
 CREATE TABLE sessions(session_id TEXT PRIMARY KEY, member TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE TABLE member_scope(member TEXT PRIMARY KEY, scope TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE TABLE ask_leases(room TEXT NOT NULL, seq INTEGER NOT NULL, owner TEXT NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,seq));
 CREATE TABLE asks_lapse_reported(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,member,seq,expires));
 CREATE TABLE claim_notes(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, note TEXT NOT NULL, ts INTEGER NOT NULL, attribution TEXT NOT NULL DEFAULT 'unattributed', PRIMARY KEY(room,path));
 CREATE TABLE member_parent(member TEXT PRIMARY KEY, parent TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE TABLE room_state(room TEXT PRIMARY KEY, state TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE TABLE member_blocks(room TEXT NOT NULL, member TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(room,member));
 CREATE TABLE admin_audit(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, action TEXT NOT NULL, target TEXT NOT NULL, detail TEXT NOT NULL);
 CREATE INDEX admin_audit_action_target_ts ON admin_audit(action, target, ts);
 CREATE TABLE policy(key TEXT PRIMARY KEY, value TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE TABLE refusals(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, member TEXT NOT NULL, room TEXT NOT NULL, operation TEXT NOT NULL, rule TEXT NOT NULL);
 CREATE INDEX refusals_member_ts ON refusals(member, ts);
 CREATE TABLE credentials(member TEXT PRIMARY KEY, token_hash BLOB NOT NULL, clearance TEXT NOT NULL, parent TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0, idle INTEGER NOT NULL DEFAULT 0, cap INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE review_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, seq INTEGER NOT NULL, to_label TEXT NOT NULL, reason TEXT NOT NULL, ts INTEGER NOT NULL, verdict TEXT, detail TEXT, resolved INTEGER, to_room TEXT NOT NULL DEFAULT '', requester TEXT NOT NULL DEFAULT '', redacted TEXT NOT NULL DEFAULT '', applied TEXT NOT NULL DEFAULT '', told INTEGER NOT NULL DEFAULT 0);
 CREATE INDEX review_queue_waiting_requester ON review_queue(requester, room, seq) WHERE resolved IS NULL;
 CREATE INDEX review_queue_waiting ON review_queue(id) WHERE resolved IS NULL;
 CREATE INDEX review_queue_unapplied ON review_queue(id) WHERE to_room<>'' AND verdict IN ('allow','redact') AND applied='';
 CREATE INDEX review_queue_untold ON review_queue(requester, room, id) WHERE told<2 AND to_room<>'';
 CREATE TABLE member_parked(member TEXT PRIMARY KEY, why TEXT NOT NULL, since INTEGER NOT NULL, back_by INTEGER NOT NULL);
 CREATE TABLE member_mode(member TEXT PRIMARY KEY, mode TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE TABLE member_attrs(member TEXT PRIMARY KEY, member_id TEXT NOT NULL, repository TEXT NOT NULL, directory TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE INDEX member_attrs_repository ON member_attrs(repository);
 CREATE TABLE claim_yields(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL DEFAULT '', ts INTEGER NOT NULL, taker TEXT NOT NULL DEFAULT '', PRIMARY KEY(room,member,path));
 CREATE TABLE ask_scopes(room TEXT NOT NULL, seq INTEGER NOT NULL, scope TEXT NOT NULL, PRIMARY KEY(room,seq));
 CREATE TABLE ask_refs(room TEXT NOT NULL, seq INTEGER NOT NULL, pos INTEGER NOT NULL, kind TEXT NOT NULL, value TEXT NOT NULL, label TEXT, snippet TEXT, PRIMARY KEY(room,seq,pos));
 CREATE TABLE claim_events(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, room TEXT NOT NULL, event TEXT NOT NULL, class TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', held INTEGER NOT NULL DEFAULT 0, waited INTEGER);
 CREATE INDEX claim_events_ts ON claim_events(ts);
 CREATE TABLE claim_conflicts_open(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL, first_ts INTEGER NOT NULL, PRIMARY KEY(room,member,path));
 CREATE TABLE read_shown(room TEXT NOT NULL, member TEXT NOT NULL, channel TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,channel,seq));
 CREATE TABLE member_trail(member TEXT PRIMARY KEY, files TEXT NOT NULL, tools TEXT NOT NULL, ts INTEGER NOT NULL);
 CREATE TABLE machine_checkpoints(room TEXT NOT NULL, member TEXT NOT NULL, body TEXT NOT NULL, ts INTEGER NOT NULL, last INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,member));
 CREATE TABLE machine_checkpoint_events(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, room TEXT NOT NULL, replaced INTEGER NOT NULL, last INTEGER NOT NULL, bytes INTEGER NOT NULL);
 CREATE INDEX machine_checkpoint_events_ts ON machine_checkpoint_events(ts);
 CREATE TABLE machine_status_events(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, room TEXT NOT NULL, class TEXT NOT NULL);
 CREATE INDEX machine_status_events_ts ON machine_status_events(ts);
 CREATE TABLE ask_routes(room TEXT NOT NULL, seq INTEGER NOT NULL, member TEXT NOT NULL, kind TEXT NOT NULL, ts INTEGER NOT NULL, told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,seq,member));
 CREATE TABLE ask_route_events(room TEXT NOT NULL, seq INTEGER NOT NULL, outcome TEXT NOT NULL, n INTEGER NOT NULL DEFAULT 0, ts INTEGER NOT NULL, PRIMARY KEY(room,seq,outcome));
 CREATE INDEX ask_route_events_ts ON ask_route_events(ts);
 CREATE TABLE claim_lapses(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, expires INTEGER NOT NULL, since INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,path,owner));
 CREATE TABLE pr_claims(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', since INTEGER NOT NULL, PRIMARY KEY(room,path));
 CREATE TABLE stats_credentials(member TEXT PRIMARY KEY, token_hash BLOB NOT NULL, rooms TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE settled_words(room TEXT NOT NULL, seq INTEGER NOT NULL, ask INTEGER NOT NULL, PRIMARY KEY(room, seq)) WITHOUT ROWID;
 CREATE INDEX settled_words_ask ON settled_words(room, ask);
 CREATE TABLE seats(name TEXT PRIMARY KEY, kind TEXT NOT NULL, holder_session TEXT NOT NULL DEFAULT '', epoch INTEGER NOT NULL DEFAULT 1, takeover_policy TEXT NOT NULL DEFAULT 'same-user', parent TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL, released INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0, forward INTEGER NOT NULL DEFAULT -1);
 CREATE TABLE delivery_attempts(room TEXT NOT NULL, seq INTEGER NOT NULL, recipient TEXT NOT NULL, attempt INTEGER NOT NULL, ts INTEGER NOT NULL, path TEXT NOT NULL, outcome TEXT NOT NULL, told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,seq,recipient,attempt));
 CREATE TABLE ask_claimants(room TEXT NOT NULL, seq INTEGER NOT NULL, owner TEXT NOT NULL, since INTEGER NOT NULL, PRIMARY KEY(room, seq, owner)) WITHOUT ROWID;
 CREATE TABLE ask_claim_cutoffs(room TEXT PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;
 CREATE TABLE store_generation(id INTEGER PRIMARY KEY CHECK(id=1), gen INTEGER NOT NULL);";

/// The messages the delivery retry run may track (#2769): direct messages, questions, mentions and the reply words of
/// `delivery::SETTLING_PREFIXES` (#3039; which member a reply is about is decided after). The candidates
/// statement and the partial index on them must say this the same way, or SQLite reads every message of the window
/// instead (#2973). It names only columns every schema version has had; the statement drops archived rows itself.
macro_rules! tracked_message {
    () => {
        "(room LIKE 'dm.%' ESCAPE '\\' OR substr(body,1,9)='question:' OR instr(body,'@')>0 \
         OR substr(body,1,11)='answer to #' OR substr(body,1,10)='declined #' OR substr(body,1,8)='failed #' \
         OR substr(body,1,9)='partial #' OR substr(body,1,11)='need-info #' OR substr(body,1,8)='closed #')"
    };
}
pub(super) use tracked_message;

/// The indexes of the delivery retry run (#2973), kept outside the schema version like `WORD_INDEX_SQL`: the newest
/// tracked messages, and the age of the attempt rows that pruning looks for. A change of `tracked_message` needs a new
/// index name, or a store keeps the old filter. `messages_tracked_ts`, the filter before #3039, is left where it exists:
/// a klatch that uses it would make it again.
pub(super) const DELIVERY_INDEX_SQL: &str = concat!(
    "CREATE INDEX IF NOT EXISTS messages_tracked_reply_ts ON messages(ts, seq) WHERE ",
    tracked_message!(),
    "; CREATE INDEX IF NOT EXISTS delivery_attempts_ts ON delivery_attempts(ts)"
);

/// The index that lets `words` find a room's protocol messages without reading its chatter (#2973): the leading
/// `WORD_HEAD` characters of each body. It is not a migration step and the schema version does not count it, so a
/// klatch that does not know it still opens the store, and SQLite keeps it up to date on that klatch's writes.
pub(super) const WORD_INDEX_SQL: &str =
    "CREATE INDEX IF NOT EXISTS messages_room_head ON messages(room, substr(body,1,3))";
/// The characters of a body that the index holds. The statement must name the same expression to use it.
pub(super) const WORD_HEAD: usize = 3;

pub(super) fn user_version(conn: &Connection) -> Result<i64> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(be)
}

pub(super) fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            params![name],
            |r| r.get(0),
        )
        .map_err(be)?;
    Ok(n > 0)
}

/// Bring a version 0 database (the prototype schema) up to version 1 in place, keeping messages,
/// cursors and claims.
pub(super) fn migrate_v0(conn: &Connection) -> Result<()> {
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
pub(super) fn migrate_v1(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE messages ADD COLUMN attribution TEXT NOT NULL DEFAULT 'unattributed';
         ALTER TABLE messages ADD COLUMN label TEXT NOT NULL DEFAULT 'public';",
    )
    .map_err(be)
}

/// Version 2 to 3: what each member has been shown of other members' claims, so a hook reports only what
/// changed. Nothing to backfill: a member that has seen nothing is shown every claim once.
pub(super) fn migrate_v2(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE claims_seen(room TEXT NOT NULL, member TEXT NOT NULL, owner TEXT NOT NULL, path TEXT NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,member,owner,path));",
    )
    .map_err(be)
}

/// Version 3 to 4: how far a hook has shown each member's messages, apart from how far the member has read.
/// Existing members start at 0, which the hook treats as "no further than the read cursor".
pub(super) fn migrate_v3(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN hook_seq INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 4 to 5: how far a `wait` has looked at each member's room, apart from the read cursor, so a filtered
/// wait does not wake again for a message it already skipped or returned while the message stays unread.
pub(super) fn migrate_v4(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN wait_seq INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 5 to 6: which stale asks were already reported to their asker, so each is reported once.
pub(super) fn migrate_v5(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE asks_reported(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,seq));",
    )
    .map_err(be)
}

/// Version 6 to 7: the status a member sets for itself in a room (`done`, `busy`, ...), shown by `who` and the board.
pub(super) fn migrate_v6(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN status TEXT;")
        .map_err(be)
}

/// Version 7 to 8: which asks were already reported to their asker as undoable by anyone here, so each is told once.
pub(super) fn migrate_v7(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE asks_escalated(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,seq));",
    )
    .map_err(be)
}

/// Version 8 to 9: the latest run of each hook event per member (time, count, size printed), so a user can see
/// the hooks are alive without asking the session. Never any content.
pub(super) fn migrate_v8(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE hook_runs(member TEXT NOT NULL, event TEXT NOT NULL, last_ts INTEGER NOT NULL, runs INTEGER NOT NULL, last_bytes INTEGER NOT NULL, PRIMARY KEY(member,event));",
    )
    .map_err(be)
}

/// Version 9 to 10: the claims members recently tried and could not take, so a conflict that closes a cycle of
/// waits can be named a deadlock. Short lived, never any content.
pub(super) fn migrate_v9(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE claim_waits(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(room,member,path));",
    )
    .map_err(be)
}

/// A member that tried to claim something and was refused is treated as still waiting for this long.
pub(super) const WAIT_WINDOW_SECS: i64 = 120;

/// Version 10 to 11: which member each harness session is, so a hook that runs after the harness dropped its own
/// record (the SessionEnd hook) can still find its member. A session id and a member name only.
pub(super) fn migrate_v10(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE sessions(session_id TEXT PRIMARY KEY, member TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 11 to 12: the scope a claim lives in and the scope a member works in (DESIGN section 27), so two
/// repositories, or two bots, can claim the same path without colliding. Existing claims keep the empty scope.
pub(super) fn migrate_v11(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE claims ADD COLUMN scope TEXT NOT NULL DEFAULT '';
         ALTER TABLE claim_waits ADD COLUMN scope TEXT NOT NULL DEFAULT '';
         CREATE TABLE member_scope(member TEXT PRIMARY KEY, scope TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 12 to 13: the last lease taken on each ask, and which lapses were already reported to the asker, so a
/// helper that failed or vanished after claiming an ask can be told to the asker once (DESIGN section 28).
pub(super) fn migrate_v12(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE ask_leases(room TEXT NOT NULL, seq INTEGER NOT NULL, owner TEXT NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,seq));
         CREATE TABLE asks_lapse_reported(room TEXT NOT NULL, member TEXT NOT NULL, seq INTEGER NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY(room,member,seq,expires));",
    )
    .map_err(be)
}

pub(super) fn migrate_v13(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE claim_notes(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, note TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(room,path));",
    )
    .map_err(be)
}

pub(super) fn migrate_v14(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE room_state(room TEXT PRIMARY KEY, state TEXT NOT NULL, ts INTEGER NOT NULL);
         CREATE TABLE member_blocks(room TEXT NOT NULL, member TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(room,member));
         CREATE TABLE admin_audit(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, action TEXT NOT NULL, target TEXT NOT NULL, detail TEXT NOT NULL);",
    )
    .map_err(be)
}

/// Version 15 to 16: whether a member muted a room (ticket #20).
pub(super) fn migrate_v15(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 16 to 17: which member's session started a member's (ticket #24).
pub(super) fn migrate_v16(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE member_parent(member TEXT PRIMARY KEY, parent TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 17 to 18: the administrator's policy and the record of refused calls (epic #9).
pub(super) fn migrate_v17(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE policy(key TEXT PRIMARY KEY, value TEXT NOT NULL, ts INTEGER NOT NULL);
         CREATE TABLE refusals(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, member TEXT NOT NULL, room TEXT NOT NULL, operation TEXT NOT NULL, rule TEXT NOT NULL);",
    )
    .map_err(be)
}

/// Version 18 to 19: a wake position of its own, so a watcher's pointer does not hide a message from a `wait` (#357).
pub(super) fn migrate_v18(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE members ADD COLUMN wake_seq INTEGER NOT NULL DEFAULT 0;")
        .map_err(be)
}

/// Version 19 to 20: the registry of issued credentials (#121).
pub(super) fn migrate_v19(conn: &Connection) -> Result<()> {
    conn.execute_batch(CREDENTIALS_TABLE).map_err(be)
}

pub(super) const CREDENTIALS_TABLE: &str = "CREATE TABLE IF NOT EXISTS credentials(member TEXT PRIMARY KEY, token_hash BLOB NOT NULL, clearance TEXT NOT NULL, parent TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0);";

/// Version 20 to 21: an optional kind and payload on a message, a typed handoff (#123).
pub(super) fn migrate_v20(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE messages ADD COLUMN kind TEXT; ALTER TABLE messages ADD COLUMN payload TEXT;",
    )
    .map_err(be)
}

/// Version 21 to 22: the work item a claim is anchored to (#125).
pub(super) fn migrate_v21(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE claims ADD COLUMN anchor TEXT NOT NULL DEFAULT '';")
        .map_err(be)
}

/// Version 22 to 23: the review queue (#48). Pointers to messages, never text.
pub(super) fn migrate_v22(conn: &Connection) -> Result<()> {
    conn.execute_batch(REVIEW_TABLE).map_err(be)
}

pub(super) const REVIEW_TABLE: &str = "CREATE TABLE IF NOT EXISTS review_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, seq INTEGER NOT NULL, to_label TEXT NOT NULL, reason TEXT NOT NULL, ts INTEGER NOT NULL, verdict TEXT, detail TEXT, resolved INTEGER);";

/// Version 23 to 24: a queued item can be a crossing (#497): where it goes, who asked, the redacted text a verdict
/// supplied, and whether the verdict has been applied. Plain columns, so an old row reads as a non-crossing item.
pub(super) fn migrate_v23(conn: &Connection) -> Result<()> {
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
pub(super) fn migrate_v24(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_parked(member TEXT PRIMARY KEY, why TEXT NOT NULL, since INTEGER NOT NULL, back_by INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 25 to 26: the ttl a claim was made with (#494), so activity can renew it to its own ttl. An existing claim
/// gets 0, which means unknown and is never renewed.
pub(super) fn migrate_v25(conn: &Connection) -> Result<()> {
    if !has_column(conn, "claims", "ttl")? {
        conn.execute_batch("ALTER TABLE claims ADD COLUMN ttl INTEGER NOT NULL DEFAULT 0;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 26 to 27: the permission mode each member's session last reported in a hook input (#553), so `klatch
/// doctor` can say a bypassing member's socket nudge is held. A member that has not reported has no row.
pub(super) fn migrate_v26(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_mode(member TEXT PRIMARY KEY, mode TEXT NOT NULL, ts INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 27 to 28: when a claim was first held and the last age milestone its owner was told about (#547). An
/// existing claim gets 0, which means unknown and is never reported.
pub(super) fn migrate_v27(conn: &Connection) -> Result<()> {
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
pub(super) fn migrate_v28(conn: &Connection) -> Result<()> {
    if !has_column(conn, "claim_waits", "told")? {
        conn.execute_batch("ALTER TABLE claim_waits ADD COLUMN told INTEGER NOT NULL DEFAULT 0;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 29 to 30: the attributes klatch observed for each member (#181): its stable member id, the repository id
/// derived from the git common directory, and the working directory. An existing member has no row until it next acts.
pub(super) fn migrate_v29(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_attrs(member TEXT PRIMARY KEY, member_id TEXT NOT NULL, repository TEXT NOT NULL, directory TEXT NOT NULL, ts INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS member_attrs_repository ON member_attrs(repository);",
    )
    .map_err(be)
}

/// Version 30 to 31: a credential renews on use (#161). `idle` is the timeout each use pushes the expiry out by and
/// `cap` the moment renewal never passes. An existing credential gets 0 for both, which means it is never renewed and
/// lapses at its own expiry.
pub(super) fn migrate_v30(conn: &Connection) -> Result<()> {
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
pub(super) fn migrate_v31(conn: &Connection) -> Result<()> {
    if !has_column(conn, "members", "status_ts")? {
        conn.execute_batch("ALTER TABLE members ADD COLUMN status_ts INTEGER NOT NULL DEFAULT 0;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 32 to 33: an index on who posted and when (#637), so the per-member rate limit counts a member's recent
/// posts by searching it instead of scanning every message.
pub(super) fn migrate_v32(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE INDEX IF NOT EXISTS messages_sender_ts ON messages(sender, ts);")
        .map_err(be)
}

/// Version 33 to 34: how much of a crossing the requester has been told (#679): 0 nothing, 1 that it waits, 2 the
/// outcome. A row that already has an outcome starts at 2 so an upgrade does not repeat old news.
pub(super) fn migrate_v33(conn: &Connection) -> Result<()> {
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
pub(super) fn migrate_v34(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS admin_audit_action_target_ts ON admin_audit(action, target, ts);",
    )
    .map_err(be)
}

/// Version 35 to 36: the record behind the `possible_overwrite` stuck event (#909). A row with an empty path marks a
/// member that was a party to a claim deadlock at `ts`; a row with a path is a claim that member released inside the
/// window after such a mark, and `taker` names the other member that then took an overlapping path (empty until then).
/// Names, paths and times only, never text; rows older than the window are deleted.
pub(super) fn migrate_v35(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS claim_yields(room TEXT NOT NULL, member TEXT NOT NULL, path TEXT NOT NULL DEFAULT '', ts INTEGER NOT NULL, taker TEXT NOT NULL DEFAULT '', PRIMARY KEY(room,member,path));",
    )
    .map_err(be)
}

/// Version 36 to 37: the scope an asker declares on an ask (#1171), one row per ask that has one. An ask with no row
/// has no declared scope, so every existing ask and every ask from an old client reads as before. Scope words only,
/// never text.
pub(super) fn migrate_v36(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ask_scopes(room TEXT NOT NULL, seq INTEGER NOT NULL, scope TEXT NOT NULL, PRIMARY KEY(room,seq));",
    )
    .map_err(be)
}

/// Whether `table` has `column`: a step run again on a database that already has the newer shape must not fail.
fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name=?2",
            params![table, column],
            |r| r.get(0),
        )
        .map_err(be)?;
    Ok(n > 0)
}

pub(super) type Step = fn(&Connection) -> Result<()>;

/// Every migration, indexed by the version it upgrades from: `MIGRATIONS[n]` takes a database at version `n` (or
/// older) to version `n + 1`.
pub(super) const MIGRATIONS: &[Step] = &[
    migrate_v0,
    migrate_v1,
    migrate_v2,
    migrate_v3,
    migrate_v4,
    migrate_v5,
    migrate_v6,
    migrate_v7,
    migrate_v8,
    migrate_v9,
    migrate_v10,
    migrate_v11,
    migrate_v12,
    migrate_v13,
    migrate_v14,
    migrate_v15,
    migrate_v16,
    migrate_v17,
    migrate_v18,
    migrate_v19,
    migrate_v20,
    migrate_v21,
    migrate_v22,
    migrate_v23,
    migrate_v24,
    migrate_v25,
    migrate_v26,
    migrate_v27,
    migrate_v28,
    migrate_v29,
    migrate_v30,
    migrate_v31,
    migrate_v32,
    migrate_v33,
    migrate_v34,
    migrate_v35,
    migrate_v36,
    migrate_v37,
    migrate_v38,
    migrate_v39,
    migrate_v40,
    migrate_v41,
    migrate_v42,
    migrate_v43,
    migrate_v44,
    migrate_v45,
    migrate_v46,
    migrate_v47,
    migrate_v48,
    migrate_v49,
    migrate_v50,
    migrate_v51,
    migrate_v52,
    migrate_v53,
    migrate_v54,
    migrate_v55,
    migrate_v56,
    migrate_v57,
    migrate_v58,
    migrate_v59,
    migrate_v60,
];

/// Version 37 to 38: the references an asker attaches to an ask (#1318), one row per ref in the order given. An ask with
/// no rows carries none, so every existing ask and every ask from an old client reads as before. Data only: klatch
/// never fetches or resolves what a ref points at.
pub(super) fn migrate_v37(conn: &Connection) -> Result<()> {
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
pub(super) fn migrate_v38(conn: &Connection) -> Result<()> {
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
pub(super) fn migrate_v39(conn: &Connection) -> Result<()> {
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

/// Version 40 to 41: the messages a capped `read` or `wait` showed out of order (#1405). A capped view puts what is
/// addressed to the reader first, so what it shows is no longer a prefix of the unread messages and a single cursor
/// cannot say what was shown. The cursor still only moves over a contiguous shown run; `read_shown` holds the seqs
/// shown beyond it, per member, room and channel (`read` for the read cursor, `wait` for the wait position of a peeking
/// or filtered wait), and a row is deleted as soon as its cursor passes it. Seqs only, never text. Existing stores
/// start empty, which is the old behaviour (every position is a prefix).
pub(super) fn migrate_v40(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS read_shown(room TEXT NOT NULL, member TEXT NOT NULL, channel TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(room,member,channel,seq));",
    )
    .map_err(be)
}

/// Version 41 to 42: the automatic machine checkpoint (#1408). `member_trail` is the working state between hooks, one row per
/// member: the distinct repo-relative paths it edited or wrote and the classes of its latest tool calls (never a
/// command, content or output). `machine_checkpoints` holds the latest checkpoint per room and member, replaced and never
/// appended. `machine_checkpoint_events` is the counts-only record the usage report reads: when, which room, whether it
/// replaced one, whether it was the last of a session, and its size in bytes. Existing stores start empty.
pub(super) fn migrate_v41(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_trail(member TEXT PRIMARY KEY, files TEXT NOT NULL, tools TEXT NOT NULL, ts INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS machine_checkpoints(room TEXT NOT NULL, member TEXT NOT NULL, body TEXT NOT NULL, ts INTEGER NOT NULL, last INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,member));
         CREATE TABLE IF NOT EXISTS machine_checkpoint_events(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, room TEXT NOT NULL, replaced INTEGER NOT NULL, last INTEGER NOT NULL, bytes INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS machine_checkpoint_events_ts ON machine_checkpoint_events(ts);",
    )
    .map_err(be)
}

/// Version 42 to 43: the machine status counts (#1403). `machine_status_events` is the counts-only record the usage
/// report reads: when, which room and which class word (`working`, `idle` or `parked`). It holds no member, tool,
/// command or text. The status itself lives in the existing `members.status` field. Existing stores start empty.
pub(super) fn migrate_v42(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS machine_status_events(id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, room TEXT NOT NULL, class TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS machine_status_events_ts ON machine_status_events(ts);",
    )
    .map_err(be)
}

/// Version 43 to 44: ask routing (#1407). `ask_routes` is who an ask is addressed to (the capable members at post time, the
/// coordinators once the lease ran out), one row per ask and member (`told` holds which surfaces already pointed a late
/// addressing out to the member: 1 the hook digest, 2 the wake count); `ask_route_events` is the counts-only record the
/// usage report reads: one row per ask and outcome (`routed`, `taken`, `lapsed`, `escalated`) with how many members it
/// concerned and when. Ids, member names and numbers, never text. Existing stores start empty, so no ask posted before
/// the upgrade is ever routed or escalated.
pub(super) fn migrate_v43(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ask_routes(room TEXT NOT NULL, seq INTEGER NOT NULL, member TEXT NOT NULL, kind TEXT NOT NULL, ts INTEGER NOT NULL, told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,seq,member));
         CREATE TABLE IF NOT EXISTS ask_route_events(room TEXT NOT NULL, seq INTEGER NOT NULL, outcome TEXT NOT NULL, n INTEGER NOT NULL DEFAULT 0, ts INTEGER NOT NULL, PRIMARY KEY(room,seq,outcome));
         CREATE INDEX IF NOT EXISTS ask_route_events_ts ON ask_route_events(ts);",
    )
    .map_err(be)
}

/// Version 44 to 45: the record of lapsed claims (#1586). `claim_lapses` holds one row per room, claim path and holder
/// whose named lease lapsed unreleased: when it ended and when it was first held (the `done` check of the
/// `lapsed_claim` stuck event needs it). It is written by the claim sweep, pruned past the report window and capped per
/// room, and holds no reason, note or text beyond the claim path the `claims` table already holds. Existing stores
/// start empty, so a lapse swept before the upgrade is not reported.
pub(super) fn migrate_v44(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS claim_lapses(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, expires INTEGER NOT NULL, since INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,path,owner));",
    )
    .map_err(be)
}

/// Version 45 to 46: two partial indexes on the waiting items of the review queue (#1744). Every crossing request runs the
/// dedupe lookup and the per-requester count, and the reviewer and judge walk the waiting items by id; without an index
/// each scanned the whole table, resolved history included. The indexes hold only unresolved rows, so they stay as small
/// as the queue that waits. Additive: no column or row changes, and an old database gains them on open.
pub(super) fn migrate_v45(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS review_queue_waiting_requester ON review_queue(requester, room, seq) WHERE resolved IS NULL;
         CREATE INDEX IF NOT EXISTS review_queue_waiting ON review_queue(id) WHERE resolved IS NULL;",
    )
    .map_err(be)
}

/// Version 46 to 47: two more partial indexes on the review queue (#1780). `review_queue_unapplied` holds the crossings
/// whose allow or redact verdict is not applied yet, the release drain's read; `review_queue_untold` holds the crossings
/// still short of their final notice, keyed by requester and room, the read of every board digest. Both reads filtered
/// on columns the waiting indexes do not cover and scanned the whole table with its history; each index drops a row when
/// it is applied or fully told, so it stays as small as the work that is left. Additive and idempotent: no column or row
/// changes, and an old database gains them when opened.
pub(super) fn migrate_v46(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS review_queue_unapplied ON review_queue(id) WHERE to_room<>'' AND verdict IN ('allow','redact') AND applied='';
         CREATE INDEX IF NOT EXISTS review_queue_untold ON review_queue(requester, room, id) WHERE told<2 AND to_room<>'';",
    )
    .map_err(be)
}

/// Version 47 to 48: when a member last said `done` (#1590). A `done` status clears on the member's next post (#260), so
/// "done: shipped" followed by "thanks all" left nothing to show the holder had finished, and a claim that lapsed after it
/// was reported as a dead producer. `done_ts` keeps the time the last `done` status was set and is not cleared by a post; the
/// lapse reading counts it when it is at or after the claim began. 0 means none (every row an old database has; those keep
/// the old reading through `status` and `status_ts`). Idempotent: the column is added once.
pub(super) fn migrate_v47(conn: &Connection) -> Result<()> {
    if !has_column(conn, "members", "done_ts")? {
        conn.execute_batch("ALTER TABLE members ADD COLUMN done_ts INTEGER NOT NULL DEFAULT 0;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 48 to 49: what the hook last told a member about its ask notes and its refused room (#1417). `notes_fp` and
/// `refused_fp` are, per member and room, a fingerprint of the last text printed (0 means nothing is standing), so a note
/// that holds for many hooks is printed once and again only when it changes. A number only, never a word of the
/// note. 0 for every existing row: the first hook after the upgrade prints as before. Idempotent: each column is
/// added once.
pub(super) fn migrate_v48(conn: &Connection) -> Result<()> {
    for column in ["notes_fp", "refused_fp"] {
        if !has_column(conn, "members", column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE members ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0;"
            ))
            .map_err(be)?;
        }
    }
    Ok(())
}

/// Version 49 to 50: how the releaser of a claim note was attributed (#2436), so the board can require proof before a
/// note ends a pull request. `unattributed` for every existing row: nothing recorded otherwise. Idempotent: the column
/// is added once.
pub(super) fn migrate_v49(conn: &Connection) -> Result<()> {
    if !has_column(conn, "claim_notes", "attribution")? {
        conn.execute_batch(
            "ALTER TABLE claim_notes ADD COLUMN attribution TEXT NOT NULL DEFAULT 'unattributed';",
        )
        .map_err(be)?;
    }
    Ok(())
}

/// Version 50 to 51: an index on the refusals of a member (#2402). The circuit breaker and the refusal throttle look up a
/// member's refusals since a moment after every refusal, and without an index each lookup scanned the whole table.
/// Additive and idempotent: no row changes, and an existing store only builds the index once.
pub(super) fn migrate_v50(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE INDEX IF NOT EXISTS refusals_member_ts ON refusals(member, ts);")
        .map_err(be)
}

/// Version 51 to 52: the `seats` table (#2771), a durable name that a session holds. Additive: a member with no row
/// is an ephemeral seat, as every member was, so no row of any table changes and the upgrade needs no data step.
/// Idempotent: the table is created once.
pub(super) fn migrate_v51(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS seats(name TEXT PRIMARY KEY, kind TEXT NOT NULL, holder_session TEXT NOT NULL DEFAULT '', epoch INTEGER NOT NULL DEFAULT 1, takeover_policy TEXT NOT NULL DEFAULT 'same-user', parent TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL, released INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0);",
    )
    .map_err(be)
}

/// Version 52 to 53: the `delivery_attempts` table (#2769), one row per retry rung of a tracked message and recipient and
/// one closing row. It holds a room, a message number, a name, a time, a path word and an outcome word, never message
/// text. Additive: no row of any table changes, a store with no rows reads as nothing tracked, and an older client
/// that never reads the table is unaffected. Idempotent: the table is created once.
pub(super) fn migrate_v52(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_attempts(room TEXT NOT NULL, seq INTEGER NOT NULL, recipient TEXT NOT NULL, attempt INTEGER NOT NULL, ts INTEGER NOT NULL, path TEXT NOT NULL, outcome TEXT NOT NULL, told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,seq,recipient,attempt));",
    )
    .map_err(be)
}

/// Version 53 to 54: the `store_generation` table (#2868), one row at most, a counter that rises when an audited act is
/// recorded. No row is made here: a store with no row reads as generation 0, so a migrated store holds exactly what it
/// held. Additive and idempotent.
pub(super) fn migrate_v53(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS store_generation(id INTEGER PRIMARY KEY CHECK(id=1), gen INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 54 to 55: `seats.forward` (#2771), the count of unread messages a released dynamic seat left, which its
/// parent is told once as a content-free line (-1: nothing to tell). Additive: every seat that exists reads -1, so no
/// row changes meaning. Idempotent: the column is added once.
pub(super) fn migrate_v54(conn: &Connection) -> Result<()> {
    if !has_column(conn, "seats", "forward")? {
        conn.execute_batch("ALTER TABLE seats ADD COLUMN forward INTEGER NOT NULL DEFAULT -1;")
            .map_err(be)?;
    }
    Ok(())
}

/// Version 55 to 56: which claim each member was shown (`claims.id`), so a lease that moves needs no write for the
/// members who saw it (#2973). `expires` stays as what it was when shown and decides nothing any more. A row that
/// showed a claim as it is now gets its id, so nothing is announced again; any other row keeps 0 and its claim is
/// news once, as before. Idempotent: the column is added and filled once.
pub(super) fn migrate_v55(conn: &Connection) -> Result<()> {
    if !has_column(conn, "claims_seen", "claim")? {
        conn.execute_batch(
            // the index is for this one statement: without it each shown row searched every claim, seconds on a
            // busy store while every other command waits
            "ALTER TABLE claims_seen ADD COLUMN claim INTEGER NOT NULL DEFAULT 0;
             CREATE INDEX claims_v55 ON claims(room, owner, path);
             UPDATE claims_seen SET claim=c.id FROM claims AS c
              WHERE c.room=claims_seen.room AND c.owner=claims_seen.owner AND c.path=claims_seen.path
                AND c.expires=claims_seen.expires;
             DROP INDEX claims_v55;",
        )
        .map_err(be)?;
    }
    Ok(())
}

/// Version 56 to 57: the pull requests named by a claim on `pr:N` (#3248), one row per room and path with the first
/// claimant, the latest claim reason and when it was first claimed, so the board keeps the pull request after the claim
/// lapses or is released. Existing stores start empty, so a claim that ended before the upgrade is not shown.
pub(super) fn migrate_v56(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS pr_claims(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', since INTEGER NOT NULL, PRIMARY KEY(room,path));",
    )
    .map_err(be)
}

/// Version 57 to 58: where a member's time went (#3071). `in_turn_secs` and `between_secs` add up the seconds that
/// ended with a run of that event, and `latest` marks the row the next gap is measured from. Durations only. Existing
/// rows start at zero with no marker: what happened before was never measured.
pub(super) fn migrate_v57(conn: &Connection) -> Result<()> {
    for column in ["in_turn_secs", "between_secs", "latest"] {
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

/// Version 58 to 59: the stats credentials (#3067), apart from the members' credentials so that no check of a member
/// ever accepts one.
pub(super) fn migrate_v58(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS stats_credentials(member TEXT PRIMARY KEY, token_hash BLOB NOT NULL, rooms TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0);",
    )
    .map_err(be)
}

/// Version 59 to 60: which messages belong to an ended ask (#2973), worked out for the history that is there.
pub(super) fn migrate_v59(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS settled_words(room TEXT NOT NULL, seq INTEGER NOT NULL, ask INTEGER NOT NULL, PRIMARY KEY(room, seq)) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS settled_words_ask ON settled_words(room, ask);",
    )
    .map_err(be)?;
    super::settled::rebuild(conn)
}
/// Version 60 to 61: who claimed each ask (#3253). The asks already there have no such record, so each room's last
/// seq is noted and an answer to an ask at or before it counts whoever wrote it.
pub(super) fn migrate_v60(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ask_claimants(room TEXT NOT NULL, seq INTEGER NOT NULL, owner TEXT NOT NULL, since INTEGER NOT NULL, PRIMARY KEY(room, seq, owner)) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS ask_claim_cutoffs(room TEXT PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;
         INSERT OR IGNORE INTO ask_claim_cutoffs(room,seq) SELECT room, MAX(seq) FROM messages GROUP BY room;",
    )
    .map_err(be)
}

/// Bring a database that is at `version` up to the current schema, one step at a time.
pub(super) fn migrate(conn: &Connection, version: i64) -> Result<()> {
    for (from, step) in MIGRATIONS.iter().enumerate() {
        if version <= from as i64 {
            step(conn)?;
        }
    }
    Ok(())
}

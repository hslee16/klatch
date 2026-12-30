//! The SQLite schema and its migrations: `SCHEMA` for a fresh database and one `migrate_vN` step per version, run in
//! order by `migrate` inside the write lock that `SqliteStore::init` holds.
use super::be;
use super::overlap::migrate_v61;
use crate::domain::Result;
use crate::store::ids::new_id;
use rusqlite::{Connection, params};

mod early;
mod late;
mod middle;
pub(super) use early::*;
pub(super) use late::*;
pub(super) use middle::*;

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
 CREATE TABLE overlap_notes(room TEXT NOT NULL, holder TEXT NOT NULL, claimer TEXT NOT NULL, path TEXT NOT NULL, since INTEGER NOT NULL, told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room, holder, claimer, path, since)) WITHOUT ROWID;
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

/// A member that tried to claim something and was refused is treated as still waiting for this long.
pub(super) const WAIT_WINDOW_SECS: i64 = 120;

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
    migrate_v61,
];

/// Bring a database that is at `version` up to the current schema, one step at a time.
pub(super) fn migrate(conn: &Connection, version: i64) -> Result<()> {
    for (from, step) in MIGRATIONS.iter().enumerate() {
        if version <= from as i64 {
            step(conn)?;
        }
    }
    Ok(())
}

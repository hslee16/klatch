//! Migration steps from 40 on. A new step goes here.

use super::*;

/// Version 40 to 41: the messages a capped `read` or `wait` showed out of order (#1405). A capped view puts what is
/// addressed to the reader first, so what it shows is no longer a prefix of the unread messages and a single cursor
/// cannot say what was shown. The cursor still only moves over a contiguous shown run; `read_shown` holds the seqs
/// shown beyond it, per member, room and channel (`read` for the read cursor, `wait` for the wait position of a peeking
/// or filtered wait), and a row is deleted as soon as its cursor passes it. Seqs only, never text. Existing stores
/// start empty, which is the old behaviour (every position is a prefix).
pub(in crate::store::sqlite) fn migrate_v40(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v41(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v42(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v43(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v44(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS claim_lapses(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, expires INTEGER NOT NULL, since INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,path,owner));",
    )
    .map_err(be)
}

/// Version 45 to 46: two partial indexes on the waiting items of the review queue (#1744). Every crossing request runs the
/// dedupe lookup and the per-requester count, and the reviewer and judge walk the waiting items by id; without an index
/// each scanned the whole table, resolved history included. The indexes hold only unresolved rows, so they stay as small
/// as the queue that waits. Additive: no column or row changes, and an old database gains them on open.
pub(in crate::store::sqlite) fn migrate_v45(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v46(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v47(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v48(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v49(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v50(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE INDEX IF NOT EXISTS refusals_member_ts ON refusals(member, ts);")
        .map_err(be)
}

/// Version 51 to 52: the `seats` table (#2771), a durable name that a session holds. Additive: a member with no row
/// is an ephemeral seat, as every member was, so no row of any table changes and the upgrade needs no data step.
/// Idempotent: the table is created once.
pub(in crate::store::sqlite) fn migrate_v51(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS seats(name TEXT PRIMARY KEY, kind TEXT NOT NULL, holder_session TEXT NOT NULL DEFAULT '', epoch INTEGER NOT NULL DEFAULT 1, takeover_policy TEXT NOT NULL DEFAULT 'same-user', parent TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL, released INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0);",
    )
    .map_err(be)
}

/// Version 52 to 53: the `delivery_attempts` table (#2769), one row per retry rung of a tracked message and recipient and
/// one closing row. It holds a room, a message number, a name, a time, a path word and an outcome word, never message
/// text. Additive: no row of any table changes, a store with no rows reads as nothing tracked, and an older client
/// that never reads the table is unaffected. Idempotent: the table is created once.
pub(in crate::store::sqlite) fn migrate_v52(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_attempts(room TEXT NOT NULL, seq INTEGER NOT NULL, recipient TEXT NOT NULL, attempt INTEGER NOT NULL, ts INTEGER NOT NULL, path TEXT NOT NULL, outcome TEXT NOT NULL, told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,seq,recipient,attempt));",
    )
    .map_err(be)
}

/// Version 53 to 54: the `store_generation` table (#2868), one row at most, a counter that rises when an audited act is
/// recorded. No row is made here: a store with no row reads as generation 0, so a migrated store holds exactly what it
/// held. Additive and idempotent.
pub(in crate::store::sqlite) fn migrate_v53(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS store_generation(id INTEGER PRIMARY KEY CHECK(id=1), gen INTEGER NOT NULL);",
    )
    .map_err(be)
}

/// Version 54 to 55: `seats.forward` (#2771), the count of unread messages a released dynamic seat left, which its
/// parent is told once as a content-free line (-1: nothing to tell). Additive: every seat that exists reads -1, so no
/// row changes meaning. Idempotent: the column is added once.
pub(in crate::store::sqlite) fn migrate_v54(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v55(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v56(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS pr_claims(room TEXT NOT NULL, path TEXT NOT NULL, owner TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', since INTEGER NOT NULL, PRIMARY KEY(room,path));",
    )
    .map_err(be)
}

/// Version 57 to 58: where a member's time went (#3071). `in_turn_secs` and `between_secs` add up the seconds that
/// ended with a run of that event, and `latest` marks the row the next gap is measured from. Durations only. Existing
/// rows start at zero with no marker: what happened before was never measured.
pub(in crate::store::sqlite) fn migrate_v57(conn: &Connection) -> Result<()> {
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
pub(in crate::store::sqlite) fn migrate_v58(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS stats_credentials(member TEXT PRIMARY KEY, token_hash BLOB NOT NULL, rooms TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0);",
    )
    .map_err(be)
}

/// Version 59 to 60: which messages belong to an ended ask (#2973), worked out for the history that is there.
pub(in crate::store::sqlite) fn migrate_v59(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS settled_words(room TEXT NOT NULL, seq INTEGER NOT NULL, ask INTEGER NOT NULL, PRIMARY KEY(room, seq)) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS settled_words_ask ON settled_words(room, ask);",
    )
    .map_err(be)?;
    super::super::settled::rebuild(conn)
}

/// Version 60 to 61: who claimed each ask (#3253). The asks already there have no such record, so each room's last
/// seq is noted and an answer to an ask at or before it counts whoever wrote it.
pub(in crate::store::sqlite) fn migrate_v60(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ask_claimants(room TEXT NOT NULL, seq INTEGER NOT NULL, owner TEXT NOT NULL, since INTEGER NOT NULL, PRIMARY KEY(room, seq, owner)) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS ask_claim_cutoffs(room TEXT PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;
         INSERT OR IGNORE INTO ask_claim_cutoffs(room,seq) SELECT room, MAX(seq) FROM messages GROUP BY room;",
    )
    .map_err(be)
}

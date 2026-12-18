//! Reads and prunes a hook makes that must not grow with history (#2973): what an open ask carries (its scope, refs and
//! working room) is read for that ask only, and the delivery retry run finds its messages and its finished trackings
//! through indexes.

use super::*;
use crate::domain::AskRef;
use crate::domain::delivery::AttemptRow;
use crate::keys::Key;
use crate::store::{AskStore, MemberStore, MessageStore, Seat};
use rusqlite::ffi;
use std::cell::Cell;
use std::os::raw::{c_int, c_uint, c_void};

const HISTORY: i64 = 1000;

/// Adds the virtual machine steps of each statement that finishes to the counter the trace was given.
unsafe extern "C" fn add_steps(
    _: c_uint,
    into: *mut c_void,
    statement: *mut c_void,
    _: *mut c_void,
) -> c_int {
    // SAFETY: a profile trace passes the finished statement, and `into` is the `Cell` of `steps`, which outlives it.
    unsafe {
        let n = ffi::sqlite3_stmt_status(statement.cast(), ffi::SQLITE_STMTSTATUS_VM_STEP, 1);
        let total = &*into.cast::<Cell<i64>>();
        total.set(total.get() + i64::from(n));
    }
    0
}

/// The result of `run` and the virtual machine steps of all the statements it made.
fn steps<T>(s: &SqliteStore, run: impl FnOnce() -> T) -> (T, i64) {
    let total = Cell::new(0i64);
    let into = std::ptr::from_ref(&total).cast_mut().cast();
    // SAFETY: the connection is open, and the trace is removed before `total` goes away.
    let out = unsafe {
        let db = s.conn.handle();
        ffi::sqlite3_trace_v2(db, ffi::SQLITE_TRACE_PROFILE, Some(add_steps), into);
        let out = run();
        ffi::sqlite3_trace_v2(db, 0, None, std::ptr::null_mut());
        out
    };
    (out, total.get())
}

fn a_ref(value: &str) -> AskRef {
    AskRef {
        kind: "pr".into(),
        value: value.into(),
        label: None,
        snippet: None,
    }
}

/// `HISTORY` asks of room `r`, each with a scope, a ref and a working room with a member and a message.
fn history(s: &SqliteStore) {
    s.conn.execute_batch("BEGIN").unwrap();
    for seq in 1..=HISTORY {
        s.conn
            .execute(
                "INSERT INTO ask_scopes(room,seq,scope) VALUES('r',?1,?2)",
                rusqlite::params![seq, format!("scope {seq}")],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO ask_refs(room,seq,pos,kind,value) VALUES('r',?1,0,'pr',?2)",
                rusqlite::params![seq, seq.to_string()],
            )
            .unwrap();
        let room = format!("ask-{seq}");
        s.conn
            .execute(
                "INSERT INTO members(room,name,joined,last_seen) VALUES(?1,'a',1,1)",
                [&room],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO messages(room,seq,mid,sender,body,ts) VALUES(?1,1,?1,'a','done',?2)",
                rusqlite::params![room, seq],
            )
            .unwrap();
    }
    s.conn.execute_batch("COMMIT").unwrap();
}

#[test]
fn the_scopes_of_the_asks_wanted_are_found_without_reading_the_others() {
    let s = store();
    history(&s);
    let (found, n) = steps(&s, || s.ask_scopes("r", &[7, HISTORY]).unwrap());
    assert_eq!(
        found,
        [
            (7, "scope 7".to_string()),
            (HISTORY, format!("scope {HISTORY}"))
        ]
    );
    assert!(n < 200, "{n} steps with {HISTORY} asks");
}

#[test]
fn the_refs_of_the_asks_wanted_are_found_without_reading_the_others() {
    let s = store();
    history(&s);
    let (found, n) = steps(&s, || s.ask_refs("r", &[7]).unwrap());
    assert_eq!(found, [(7, vec![a_ref("7")])]);
    assert!(n < 200, "{n} steps with {HISTORY} asks");
}

#[test]
fn the_working_rooms_wanted_are_listed_without_reading_the_others() {
    let s = store();
    history(&s);
    let names = ["ask-7".to_string(), "ask-none".to_string()];
    let (found, n) = steps(&s, || s.rooms_named(&names).unwrap());
    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            found[0].name.as_str(),
            found[0].members,
            found[0].last_activity
        ),
        ("ask-7", 1, 7)
    );
    assert!(n < 200, "{n} steps with {HISTORY} working rooms");
}

#[test]
fn an_open_ask_carries_its_own_scope_refs_and_working_room_at_a_cost_the_others_do_not_add_to() {
    let cost = |old: bool| {
        let s = store();
        if old {
            history(&s);
        }
        let asker = Seat::new("r", "a");
        let seq = HISTORY + 1;
        // the history's rows are under seqs the room has no message at, so only the ask below is open
        s.conn
            .execute(
                "INSERT INTO messages(room,seq,mid,sender,body,ts) VALUES('r',?1,'x','a','talk',1)",
                [HISTORY],
            )
            .unwrap();
        assert_eq!(s.post(asker, "seeking: now", 5).unwrap().seq, seq);
        s.set_ask_scope("r", seq, "mine").unwrap();
        s.set_ask_refs("r", seq, &[a_ref("9")]).unwrap();
        s.join(&format!("ask-{seq}"), "a", 6).unwrap();
        let (asks, n) = steps(&s, || s.open_asks("r", 10).unwrap());
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].scope.as_deref(), Some("mine"));
        assert_eq!(asks[0].refs, [a_ref("9")]);
        assert_eq!(asks[0].room.as_ref().map(|r| r.members), Some(1));
        n
    };
    let (empty, full) = (cost(false), cost(true));
    assert!(
        full < empty + 100,
        "{empty} steps in a new store, {full} after {HISTORY} asks"
    );
}

/// `n` messages of the lobby: every second one mentions a member, the rest is chatter.
fn talk(s: &SqliteStore, n: i64) {
    s.conn.execute_batch("BEGIN").unwrap();
    for i in 1..=n {
        let body = if i % 2 == 0 { "@b look" } else { "just talk" };
        s.conn
            .execute(
                "INSERT INTO messages(room,seq,mid,sender,body,ts) VALUES('r',?1,?1,'a',?2,?1)",
                rusqlite::params![i, body],
            )
            .unwrap();
    }
    s.conn.execute_batch("COMMIT").unwrap();
}

#[test]
fn the_newest_messages_to_track_are_found_at_a_cost_older_ones_do_not_add_to() {
    let cost = |n: i64| {
        let s = store();
        talk(&s, n);
        let (found, steps) = steps(&s, || s.tracking_candidates(1, n, 200).unwrap());
        assert_eq!(found.len(), 200);
        assert_eq!(found[0].1.seq, n);
        assert_eq!(found[199].1.seq, n - 398);
        steps
    };
    let (few, many) = (cost(1000), cost(8000));
    assert!(
        many < few + 100,
        "{few} steps for 1000 messages, {many} for 8000"
    );
}

#[test]
fn chatter_that_is_never_tracked_is_not_read_to_find_the_messages_that_are() {
    let s = store();
    talk(&s, 2);
    s.conn.execute_batch("BEGIN").unwrap();
    for i in 3..5000i64 {
        s.conn
            .execute(
                "INSERT INTO messages(room,seq,mid,sender,body,ts) VALUES('r',?1,?1,'a','just talk',?1)",
                [i],
            )
            .unwrap();
    }
    s.conn.execute_batch("COMMIT").unwrap();
    let (found, n) = steps(&s, || s.tracking_candidates(1, 9000, 200).unwrap());
    assert_eq!(found.len(), 1);
    assert!(n < 200, "{n} steps for 5000 messages of chatter");
}

fn attempt(seq: i64, attempt: i64, ts: i64) -> AttemptRow {
    AttemptRow {
        room: "r".into(),
        seq,
        recipient: "b".into(),
        attempt,
        ts,
        path: "hook".into(),
        outcome: "tried".into(),
        told: false,
    }
}

#[test]
fn finished_trackings_are_pruned_without_reading_the_recent_ones() {
    let s = store();
    s.conn.execute_batch("BEGIN").unwrap();
    for seq in 1..=2000 {
        s.conn
            .execute(
                "INSERT INTO delivery_attempts(room,seq,recipient,attempt,ts,path,outcome,told)
                 VALUES('r',?1,'b',1,500,'hook','tried',0)",
                [seq],
            )
            .unwrap();
    }
    s.conn.execute_batch("COMMIT").unwrap();
    // one finished long ago; one with an old rung and a recent one, which stays whole
    s.record_attempt(&attempt(3001, 1, 1)).unwrap();
    s.record_attempt(&attempt(3001, 2, 2)).unwrap();
    s.record_attempt(&attempt(3002, 1, 1)).unwrap();
    s.record_attempt(&attempt(3002, 2, 500)).unwrap();
    let (gone, n) = steps(&s, || s.prune_attempts(100).unwrap());
    assert_eq!(gone, 2);
    assert!(s.attempts_of("r", 3001, "b").unwrap().is_empty());
    assert_eq!(s.attempts_of("r", 3002, "b").unwrap().len(), 2);
    assert!(n < 500, "{n} steps with 2000 recent trackings");
}

#[test]
fn a_store_without_the_delivery_indexes_gets_them_at_the_next_open_and_keeps_its_schema_version() {
    let d = crate::store::test_dir::TestDir::new("delivery-index");
    let path = d.join("k.db");
    let key = Key::from_bytes([7; 32]);
    let indexes = |s: &SqliteStore| -> (i64, i64) {
        let one = |sql: &str| s.conn.query_row(sql, [], |r| r.get(0)).unwrap();
        (
            one(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('messages_tracked_reply_ts','delivery_attempts_ts')",
            ),
            one("PRAGMA user_version"),
        )
    };
    let version = {
        let s = SqliteStore::open(&path, &key).unwrap();
        s.conn
            .execute_batch(
                "DROP INDEX IF EXISTS messages_tracked_reply_ts; DROP INDEX IF EXISTS delivery_attempts_ts",
            )
            .unwrap();
        indexes(&s).1
    };
    let s = SqliteStore::open(&path, &key).unwrap();
    assert_eq!(indexes(&s), (2, version));
}

/// A store an older klatch made has the index of the narrower filter under the old name: it is left for that klatch, and
/// the new one is made beside it.
#[test]
fn a_store_with_the_older_tracked_index_gets_the_wider_one_beside_it() {
    let d = crate::store::test_dir::TestDir::new("delivery-index-older");
    let path = d.join("k.db");
    let key = Key::from_bytes([7; 32]);
    SqliteStore::open(&path, &key)
        .unwrap()
        .conn
        .execute_batch(
            "DROP INDEX messages_tracked_reply_ts;
             CREATE INDEX messages_tracked_ts ON messages(ts, seq) WHERE (room LIKE 'dm.%' ESCAPE '\\' OR substr(body,1,9)='question:' OR instr(body,'@')>0)",
        )
        .unwrap();
    let s = SqliteStore::open(&path, &key).unwrap();
    let n: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('messages_tracked_ts','messages_tracked_reply_ts')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 2);
    talk(&s, 2);
    let (found, n) = steps(&s, || s.tracking_candidates(1, 9000, 200).unwrap());
    assert_eq!(found.len(), 1);
    assert!(n < 200, "{n} steps");
}

/// A store that already has working rooms when it first gets the exit table marks each of their members to be looked
/// at once, so rooms closed before the upgrade are left too.
#[test]
fn an_older_store_has_its_working_room_members_looked_at_once() {
    let path = crate::store::test_dir::temp_db("ask-exit-backfill");
    let wait = std::time::Duration::from_secs(5);
    let open =
        || SqliteStore::open_with_timeout(&path, &crate::store::insecure_test_key(), wait).unwrap();
    {
        let s = open();
        s.join("ask-1", "a", 1).unwrap();
        s.join("lobby", "a", 1).unwrap();
        s.conn.execute_batch("DROP TABLE ask_room_exits").unwrap();
    }
    let s = open();
    assert_eq!(s.ask_exits_due("a").unwrap(), ["ask-1"]);
    s.drop_ask_exit("ask-1", "a").unwrap();
    drop(s);
    assert!(open().ask_exits_due("a").unwrap().is_empty(), "once only");
}

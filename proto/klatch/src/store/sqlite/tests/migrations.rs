use super::*;
use crate::domain::Attribution;
use crate::store::NewAudit;

fn version(s: &SqliteStore) -> i64 {
    s.conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

/// The store at `path`, opened (and so migrated) with the test key.
fn open(path: &std::path::Path) -> SqliteStore {
    SqliteStore::open(path, &crate::store::insecure_test_key()).unwrap()
}

/// The one number a query returns.
fn count(s: &SqliteStore, sql: &str) -> i64 {
    s.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// How many schema objects of this kind (`table`, `index`) have this name.
fn objects_named(s: &SqliteStore, kind: &str, name: &str) -> i64 {
    s.conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type=?1 AND name=?2",
            [kind, name],
            |r| r.get(0),
        )
        .unwrap()
}

/// A current store seeded by `seed`, then made to look like one written at schema version `from` by `undo` (the SQL that
/// removes what the later steps added), reopened and so migrated. It must be at the current version again. The store
/// comes first, so it is dropped before its directory.
fn migrated_from(
    tag: &str,
    from: i64,
    seed: impl FnOnce(&SqliteStore),
    undo: &str,
) -> (SqliteStore, TempDb) {
    let path = temp_db(tag);
    {
        let s = open(&path);
        seed(&s);
        s.conn
            .execute_batch(&format!("{undo} PRAGMA user_version = {from};"))
            .unwrap();
    }
    let s = open(&path);
    assert_eq!(version(&s), SCHEMA_VERSION);
    (s, path)
}

/// A database written with raw SQL on a keyed connection (an old schema built by hand), opened and so migrated.
fn migrated_from_sql(tag: &str, sql: &str) -> (SqliteStore, TempDb) {
    let path = temp_db(tag);
    keyed(&path).execute_batch(sql).unwrap();
    let s = open(&path);
    assert_eq!(version(&s), SCHEMA_VERSION);
    (s, path)
}

/// A database written by an old binary (a fixture file), encrypted as the store is and opened, and so migrated.
fn migrated_from_fixture(tag: &str, bytes: &[u8]) -> (SqliteStore, TempDb) {
    let path = temp_db(tag);
    std::fs::write(&path, bytes).unwrap();
    crate::store::encrypt::ensure_encrypted(&path, &crate::store::insecure_test_key()).unwrap();
    let s = open(&path);
    assert_eq!(version(&s), SCHEMA_VERSION);
    (s, path)
}

/// A database written by the original single-file prototype (commit 46e4e08, schema version 0):
/// room `core` with bob's messages alpha, beta, gamma and alice's cursor after beta; room `side` with
/// carol's `other`; and bob's claim on `src/a.rs`. Regenerate only by building that commit.
const PROTOTYPE_V0: &[u8] = include_bytes!("../../../../fixtures/store/prototype-v0.db");

/// A database written by the binary at schema version 2 (after PR #151): room `core`, alice's message
/// `hello from v2` and bob's claim on `src/lib.rs`. Regenerate only by building that release.
const RELEASE_V2: &[u8] = include_bytes!("../../../../fixtures/store/prototype-v2.db");

/// The schema of version 0 (the prototype's three tables), before any rows.
const V0_TABLES: &str = "CREATE TABLE members(room TEXT, name TEXT, joined INTEGER, last_seen INTEGER, last_id INTEGER DEFAULT 0, PRIMARY KEY(room,name));
     CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT, sender TEXT, body TEXT, ts INTEGER);
     CREATE TABLE claims(id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT, path TEXT, owner TEXT, reason TEXT, expires INTEGER);";

/// How many messages are in the local tenant with their member set to their sender (what the tenant migration fills in).
const LOCAL_MESSAGES: &str = "SELECT COUNT(*) FROM messages WHERE tenant='local' AND member=sender";

#[test]
fn an_old_database_is_migrated_in_place() {
    let rows = "INSERT INTO messages(room,sender,body,ts) VALUES('r','bob','m1',1),('r','bob','m2',2),('r2','bob','m3',3),('r','bob','m4',4);
         INSERT INTO members(room,name,joined,last_seen,last_id) VALUES('r','alice',1,1,2);
         INSERT INTO claims(room,path,owner,reason,expires) VALUES('r','src','bob','why',100);";
    let (s, path) = migrated_from_sql("migrate", &format!("{V0_TABLES}\n{rows}"));
    let unread = s.read(Seat::new("r", "alice"), false, 5).unwrap();
    assert_eq!(unread.len(), 1, "cursor must survive the migration");
    assert_eq!((unread[0].body.as_str(), unread[0].seq), ("m4", 3));
    assert_eq!(unread[0].id.len(), 26);
    assert_eq!(s.post(Seat::new("r2", "bob"), "m5", 6).unwrap().seq, 2);
    assert_eq!(s.claims("r", 1).unwrap()[0].owner, "bob");
    assert_eq!(count(&s, LOCAL_MESSAGES), 5);
    drop(s);
    open(&path); // reopening a migrated database is a no-op
}

#[test]
fn a_version_25_database_gains_the_claim_ttl_and_its_old_claims_are_not_renewed() {
    // make it look like a store written before the column existed
    let (s, _db) = migrated_from(
        "migrate-v25-ttl",
        25,
        |s| {
            s.claim(&ClaimRequest::new(("r", "bob"), "old.rs", 600, ""), 0)
                .unwrap();
        },
        "ALTER TABLE claims DROP COLUMN ttl;",
    );
    assert_eq!(s.claims("r", 1).unwrap()[0].path, "old.rs");
    // Its original ttl is unknown (0), so activity leaves it to lapse at its own lease.
    s.touch("r", "bob", 500).unwrap();
    assert_eq!(s.claims("r", 1).unwrap()[0].expires, 600);
}

#[test]
fn a_version_26_database_gains_the_member_mode_table_and_keeps_its_data() {
    let (s, _db) = migrated_from(
        "migrate-v26-mode",
        26,
        |s| s.join("r", "alice", 1).unwrap(),
        "DROP TABLE member_mode;",
    );
    assert_eq!(s.members("r").unwrap()[0].name, "alice");
    assert!(s.member_modes().unwrap().is_empty());
    s.note_member_mode("alice", "default", 5).unwrap();
    assert_eq!(s.member_modes().unwrap().len(), 1);
}

#[test]
fn a_fresh_database_is_at_the_current_schema_version() {
    assert_eq!(version(&store()), SCHEMA_VERSION);
}

#[test]
fn a_version_1_database_is_migrated_to_the_current_version_and_keeps_its_messages() {
    let (s, path) = migrated_from_sql(
        "migrate-v1",
        "CREATE TABLE members(tenant TEXT NOT NULL DEFAULT 'local', room TEXT, name TEXT, joined INTEGER, last_seen INTEGER, last_seq INTEGER DEFAULT 0, PRIMARY KEY(room,name));
         CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT, tenant TEXT NOT NULL DEFAULT 'local', room TEXT NOT NULL, seq INTEGER NOT NULL, mid TEXT NOT NULL, sender TEXT, member TEXT, body TEXT, ts INTEGER);
         CREATE UNIQUE INDEX messages_room_seq ON messages(room, seq);
         CREATE UNIQUE INDEX messages_mid ON messages(mid);
         CREATE TABLE claims(id INTEGER PRIMARY KEY AUTOINCREMENT, tenant TEXT NOT NULL DEFAULT 'local', room TEXT, path TEXT, owner TEXT, member TEXT, reason TEXT, expires INTEGER);
         INSERT INTO messages(room,seq,mid,sender,member,body,ts) VALUES('r',1,'01HZX3K9Q2ABCDEFGHJKMNPQRS','bob','bob','old one',1),('r',2,'01HZX3K9Q3ABCDEFGHJKMNPQRT','bob','bob','old two',2);
         PRAGMA user_version = 1;",
    );
    let old = s.tail("r", 0, 10).unwrap();
    assert_eq!(old.len(), 2);
    assert!(
        old.iter()
            .all(|m| m.attribution == Attribution::Unattributed && m.label == "public"),
        "unknown history is reported as unattributed and public"
    );
    assert_eq!(old[0].id, "01HZX3K9Q2ABCDEFGHJKMNPQRS", "ids survive");
    let new = NewMessage::new(("r", "carol"), Attribution::Verified, "internal", "new");
    assert_eq!(s.post_as(&new, 3).unwrap().seq, 3);
    assert_eq!(
        s.tail("r", 2, 10).unwrap()[0].attribution,
        Attribution::Verified
    );
    drop(s);
    let again = open(&path);
    assert_eq!(
        version(&again),
        SCHEMA_VERSION,
        "reopening a migrated database is a no-op"
    );
}

#[test]
fn a_version_0_database_now_migrates_all_the_way_to_23() {
    let rows = "INSERT INTO messages(room,sender,body,ts) VALUES('r','bob','m1',1);";
    let (s, _db) = migrated_from_sql("migrate-v0-to-2", &format!("{V0_TABLES}\n{rows}"));
    let m = &s.tail("r", 0, 10).unwrap()[0];
    assert_eq!(
        (m.attribution, m.label.as_str()),
        (Attribution::Unattributed, "public")
    );
}

#[test]
fn a_version_two_database_migrates_to_seventeen_with_everything_intact() {
    let (s, _db) = migrated_from_fixture("real-v2", RELEASE_V2);
    let core = s.tail("core", 0, 10).unwrap();
    assert_eq!(core.len(), 1);
    assert_eq!(core[0].body, "hello from v2");
    assert_eq!(s.claims("core", 1).unwrap().len(), 1);
    // the new table works on the migrated database
    let (added, released) = changes(&s, "core", "alice", 1);
    assert_eq!(added, vec![pair("bob", "src/lib.rs")]);
    assert!(released.is_empty());
    assert_eq!(changes(&s, "core", "alice", 2), (vec![], vec![]));
}

/// What the real prototype database held in `messages`: per-room seq backfilled in the original order, ids assigned and
/// distinct, every row unattributed and public.
fn check_prototype_messages(s: &SqliteStore) {
    let core = s.tail("core", 0, 10).unwrap();
    assert_eq!(
        core.iter()
            .map(|m| (m.seq, m.sender.as_str(), m.body.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, "bob", "alpha"), (2, "bob", "beta"), (3, "bob", "gamma")]
    );
    let side = s.tail("side", 0, 10).unwrap();
    assert_eq!((side[0].seq, side[0].body.as_str()), (1, "other"));
    let all: Vec<_> = core.iter().chain(side.iter()).collect();
    let ids: std::collections::HashSet<_> = all.iter().map(|m| m.id.clone()).collect();
    assert_eq!(ids.len(), 4);
    assert!(ids.iter().all(|id| id.len() == 26));
    assert!(
        all.iter()
            .all(|m| m.attribution == Attribution::Unattributed && m.label == "public")
    );
}

/// What it held besides messages: the read cursor, the members, and the claim with its expiry.
fn check_prototype_members_and_claims(s: &SqliteStore) {
    // alice had read through beta in the prototype, so only gamma is unread
    let unread = s.read(Seat::new("core", "alice"), false, 1).unwrap();
    assert_eq!(
        unread.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(),
        vec!["gamma"],
        "the cursor survived"
    );
    let names = |room: &str| -> Vec<String> {
        s.members(room)
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect()
    };
    assert_eq!(names("core"), vec!["alice", "bob"]);
    assert_eq!(names("side")[0], "carol");
    let expires = count(s, "SELECT expires FROM claims");
    let c = &s.claims("core", expires - 100).unwrap()[0];
    assert_eq!(
        (c.owner.as_str(), c.path.as_str(), c.reason.as_str()),
        ("bob", "src/a.rs", "prototype claim")
    );
}

/// The migrated prototype database keeps working: a new post continues the seq and carries the tenant.
fn check_migrated_prototype_keeps_working(s: &SqliteStore) {
    let posted = s.post(Seat::new("core", "dave"), "after the migration", 5);
    assert_eq!(posted.unwrap().seq, 4);
    assert_eq!(count(s, LOCAL_MESSAGES), 5);
}

#[test]
fn a_database_written_by_the_real_prototype_migrates_with_everything_intact() {
    let (s, _db) = migrated_from_fixture("real-v0", PROTOTYPE_V0);
    check_prototype_messages(&s);
    check_prototype_members_and_claims(&s);
    check_migrated_prototype_keeps_working(&s);
}

#[test]
fn a_version_27_database_gains_the_claim_age_and_its_old_claims_are_never_reported() {
    let (s, _db) = migrated_from(
        "migrate-v27-age",
        27,
        |s| {
            s.claim(
                &ClaimRequest::new(("r", "bob"), "old.rs", 86_400, ""),
                1_000,
            )
            .unwrap();
        },
        "ALTER TABLE claims DROP COLUMN since; ALTER TABLE claims DROP COLUMN age_noted;",
    );
    assert!(s.claim_ages("r", "bob", 100_000).unwrap().is_empty());
}

/// Bob holds `f.rs` and alice waits for it (her claim is refused).
fn a_wait(s: &SqliteStore) {
    s.claim(&ClaimRequest::new(("r", "bob"), "f.rs", 1_000, ""), 10)
        .unwrap();
    let waiting = s.claim(&ClaimRequest::new(("r", "alice"), "f.rs", 1_000, ""), 11);
    assert!(waiting.is_err());
}

#[test]
fn a_version_28_database_gains_the_wait_mark_and_its_old_waits_tell_nobody() {
    let (s, _db) = migrated_from(
        "migrate-v28-told",
        28,
        a_wait,
        "ALTER TABLE claim_waits DROP COLUMN told;",
    );
    assert!(s.deadlock_notices("r", "alice", 12).unwrap().is_empty());
}

/// How many times another connection has seen the file change: a commit that wrote nothing does not count.
fn data_version(c: &Connection) -> i64 {
    c.query_row("PRAGMA data_version", [], |r| r.get(0))
        .unwrap()
}

/// Whether initialising the store at `path` (which migrates it when it is behind) wrote to the file, as another
/// connection sees it. The store must be at the current version afterwards.
fn opening_writes(path: &std::path::Path) -> bool {
    let watcher = keyed(path);
    let before = data_version(&watcher);
    let s = SqliteStore::init(keyed(path)).unwrap();
    assert_eq!(version(&s), crate::store::sqlite::schema::SCHEMA_VERSION);
    data_version(&watcher) != before
}

#[test]
fn a_store_already_at_the_current_version_is_not_written_to_when_opened() {
    let path = temp_db("gate-current");
    drop(open(&path));
    assert!(
        !opening_writes(&path),
        "opening a current store wrote to it (it was migrated again)"
    );
}

#[test]
fn a_store_one_version_behind_is_written_to_when_opened() {
    // the other side of the boundary: the same watcher sees the migration commit
    let path = temp_db("gate-behind");
    open(&path)
        .conn
        .execute_batch("ALTER TABLE claim_waits DROP COLUMN told; PRAGMA user_version = 28;")
        .unwrap();
    assert!(opening_writes(&path), "the migration did not run");
}

#[test]
fn a_version_29_database_gains_the_member_attributes_table_and_keeps_its_data() {
    let seed = |s: &SqliteStore| {
        s.join("r", "alice", 1).unwrap();
        s.set_member_scope("alice", "git:a", 2).unwrap();
    };
    let (s, _db) = migrated_from("migrate-v29-attrs", 29, seed, "DROP TABLE member_attrs;");
    assert_eq!(s.members("r").unwrap()[0].name, "alice");
    assert_eq!(s.member_scope("alice").unwrap().as_deref(), Some("git:a"));
    assert_eq!(s.member_attrs("alice").unwrap(), None);
    let attrs = crate::domain::MemberAttrs::new("m-1", "git:a-1", "/w/a");
    s.note_member_attrs("alice", &attrs, 5).unwrap();
    assert_eq!(s.member_attrs("alice").unwrap(), Some(attrs));
}

#[test]
fn a_version_30_database_gains_the_credential_renewal_columns_and_its_credential_never_renews() {
    let credential = crate::store::NewCredential {
        member: "w-1",
        token_hash: &[1; 32],
        clearance: "private",
        parent: "lead",
        ttl: 600,
        max_life: 0,
    };
    // make it look like a store written before the columns existed
    let (s, _db) = migrated_from(
        "migrate-v30-renewal",
        30,
        |s| s.issue_credential(&credential, 1_000).unwrap(),
        "ALTER TABLE credentials DROP COLUMN idle; ALTER TABLE credentials DROP COLUMN cap;",
    );
    let c = s.credential("w-1").unwrap().unwrap();
    assert_eq!((c.expires, c.idle, c.cap), (1_600, 0, 0));
    // an old credential lapses at its own expiry: use does not renew it
    assert_eq!(s.renew_credential("w-1", 1_300, 60).unwrap(), None);
}

#[test]
fn a_database_from_before_status_ages_gains_the_column_and_keeps_its_statuses() {
    let (s, _db) = migrated_from(
        "migrate-v31-status-ts",
        31,
        |s| s.set_status(Seat::new("r", "alice"), "done", 5).unwrap(),
        "ALTER TABLE members DROP COLUMN status_ts;",
    );
    let m = &s.members("r").unwrap()[0];
    assert_eq!((m.status.as_deref(), m.status_ts), (Some("done"), 0));
}

#[test]
fn a_database_from_before_the_sender_index_gains_it_and_keeps_its_messages() {
    let seed = |s: &SqliteStore| {
        s.post(Seat::new("r", "bob"), "kept", 5).unwrap();
    };
    let (s, _db) = migrated_from(
        "migrate-v32-sender-ts",
        32,
        seed,
        "DROP INDEX messages_sender_ts;",
    );
    assert_eq!(objects_named(&s, "index", "messages_sender_ts"), 1);
    assert_eq!(s.posts_since("bob", 0).unwrap(), vec![5]);
}

#[test]
fn a_version_34_database_gains_the_audit_lookup_index_and_keeps_its_rows() {
    let audit = NewAudit {
        action: "renew-credential",
        target: "bob",
        detail: "kept",
    };
    let (s, _db) = migrated_from(
        "migrate-v34-audit-index",
        34,
        |s| s.record_audit(&audit, 7).unwrap(),
        "DROP INDEX admin_audit_action_target_ts;",
    );
    assert_eq!(
        objects_named(&s, "index", "admin_audit_action_target_ts"),
        1
    );
    assert_eq!(
        s.last_audit_ts("renew-credential", "bob", 0).unwrap(),
        Some(7)
    );
}

#[test]
fn a_version_35_database_gains_the_claim_yields_table_and_keeps_its_claims() {
    let seed = |s: &SqliteStore| {
        s.claim(&ClaimRequest::new(("r", "alice"), "p", 500, ""), 1)
            .unwrap();
    };
    let (s, _db) = migrated_from(
        "migrate-v35-claim-yields",
        35,
        seed,
        "DROP TABLE claim_yields;",
    );
    assert_eq!(objects_named(&s, "table", "claim_yields"), 1);
    assert_eq!(s.claims("r", 2).unwrap().len(), 1);
    assert!(s.claim_overwrites("r", 2).unwrap().is_empty());
}

/// Alice posts one ask (`seeking: old`) at time 1.
fn an_old_ask(s: &SqliteStore) {
    s.post(Seat::new("r", "alice"), "seeking: old", 1).unwrap();
}

#[test]
fn a_version_36_database_gains_the_ask_scopes_table_and_its_old_asks_have_no_scope() {
    let (s, _db) = migrated_from(
        "migrate-v36-ask-scopes",
        36,
        an_old_ask,
        "DROP TABLE ask_scopes;",
    );
    assert_eq!(objects_named(&s, "table", "ask_scopes"), 1);
    let asks = s.open_asks("r", 2).unwrap();
    assert_eq!((asks.len(), asks[0].scope.clone()), (1, None));
    s.set_ask_scope("r", asks[0].seq, "git:foo").unwrap();
    assert_eq!(
        s.open_asks("r", 3).unwrap()[0].scope.as_deref(),
        Some("git:foo")
    );
}

/// The seq of a new ask by alice in `room`.
fn ask(s: &SqliteStore, room: &str, text: &str) -> i64 {
    s.post(Seat::new(room, "alice"), text, 1).unwrap().seq
}

#[test]
fn an_ask_scope_is_kept_per_room_and_ask_and_a_second_declaration_replaces_the_first() {
    let s = store();
    let a = ask(&s, "r", "seeking: one");
    let b = ask(&s, "r", "seeking: two");
    let c = ask(&s, "q", "seeking: three");
    s.set_ask_scope("r", a, "git:foo").unwrap();
    s.set_ask_scope("r", a, "git:bar").unwrap();
    s.set_ask_scope("q", c, "bot:grok").unwrap();
    let in_r = s.open_asks("r", 2).unwrap();
    let scope = |n: i64| in_r.iter().find(|x| x.seq == n).unwrap().scope.clone();
    assert_eq!(scope(a).as_deref(), Some("git:bar"));
    assert_eq!(scope(b), None);
    assert_eq!(
        s.ask_scopes("q", &[c]).unwrap(),
        vec![(c, "bot:grok".to_string())]
    );
}

#[test]
fn the_last_audit_lookup_uses_the_audit_index() {
    let s = store();
    let mut stmt = s
        .conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT MAX(ts) FROM admin_audit WHERE action=?1 AND target=?2 AND ts>=?3",
        )
        .unwrap();
    let plan: Vec<String> = stmt
        .query_map(rusqlite::params!["a", "t", 0], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let plan = plan.join(" | ");
    assert!(
        plan.contains("admin_audit_action_target_ts"),
        "plan: {plan}"
    );
    assert!(!plan.contains("SCAN"), "plan: {plan}");
}

#[test]
fn a_version_37_database_gains_the_ask_refs_table_and_its_old_asks_have_no_refs() {
    let (s, _db) = migrated_from(
        "migrate-v37-ask-refs",
        37,
        an_old_ask,
        "DROP TABLE ask_refs;",
    );
    assert_eq!(objects_named(&s, "table", "ask_refs"), 1);
    let asks = s.open_asks("r", 2).unwrap();
    assert_eq!((asks.len(), asks[0].refs.len()), (1, 0));
    let r = crate::domain::AskRef {
        kind: "pr".into(),
        value: "#1".into(),
        ..Default::default()
    };
    s.set_ask_refs("r", asks[0].seq, std::slice::from_ref(&r))
        .unwrap();
    assert_eq!(s.open_asks("r", 3).unwrap()[0].refs, vec![r]);
}

/// An ask reference with a label and a two-line snippet that holds an escape sequence.
fn ask_ref(kind: &str, value: &str) -> crate::domain::AskRef {
    crate::domain::AskRef {
        kind: kind.into(),
        value: value.into(),
        label: Some(format!("label {value}")),
        snippet: Some(format!("line 1 of {value}\nline 2\u{1b}[0m")),
    }
}

#[test]
fn ask_refs_keep_their_order_per_room_and_ask_and_a_second_set_replaces_the_first() {
    let s = store();
    let a = ask(&s, "r", "seeking: one");
    let c = ask(&s, "q", "seeking: two");
    let r = ask_ref;
    s.set_ask_refs("r", a, &[r("pr", "#1"), r("log", "ci"), r("pr", "#2")])
        .unwrap();
    s.set_ask_refs("q", c, &[r("tool", "grep")]).unwrap();
    let got = s.ask_refs("r", &[a]).unwrap();
    assert_eq!(got.len(), 1);
    let values: Vec<&str> = got[0].1.iter().map(|x| x.value.as_str()).collect();
    assert_eq!(values, ["#1", "ci", "#2"]);
    assert_eq!(got[0].1[1], r("log", "ci"));
    s.set_ask_refs("r", a, &[r("doc", "d")]).unwrap();
    assert_eq!(s.ask_refs("r", &[a]).unwrap()[0].1.len(), 1);
    assert_eq!(s.ask_refs("q", &[c]).unwrap()[0].1[0].value, "grep");
    // an empty set clears the ask's refs
    s.set_ask_refs("r", a, &[]).unwrap();
    assert!(s.ask_refs("r", &[a]).unwrap().is_empty());
}

/// Bob claims `old.rs` for 600 seconds at time `at`.
fn an_old_claim(s: &SqliteStore, at: i64) {
    s.claim(&ClaimRequest::new(("r", "bob"), "old.rs", 600, ""), at)
        .unwrap();
}

/// Each of `tables` exists once.
fn assert_tables(s: &SqliteStore, tables: &[&str]) {
    for table in tables {
        assert_eq!(objects_named(s, "table", table), 1, "{table}");
    }
}

#[test]
fn a_version_38_database_gains_the_claim_event_tables_and_starts_with_no_history() {
    let (s, _db) = migrated_from(
        "migrate-v38-claim-events",
        38,
        |s| an_old_claim(s, 0),
        "DROP TABLE claim_events; DROP TABLE claim_conflicts_open;",
    );
    assert_tables(&s, &["claim_events", "claim_conflicts_open"]);
    let events = "SELECT COUNT(*) FROM claim_events";
    assert_eq!(count(&s, events), 0, "history starts empty");
    // the old claim still works and the new record starts
    assert_eq!(s.claims("r", 1).unwrap()[0].path, "old.rs");
    s.claim(&ClaimRequest::new(("r", "bob"), "new.rs", 600, ""), 2)
        .unwrap();
    assert_eq!(count(&s, events), 1);
    const { assert!(SCHEMA_VERSION >= 42) };
}

#[test]
fn a_version_39_database_gains_the_hook_byte_columns_and_its_old_runs_start_at_zero_bytes() {
    let (s, _db) = migrated_from(
        "migrate-v39-hook-bytes",
        39,
        |_| {},
        "DROP TABLE hook_runs;
         CREATE TABLE hook_runs(member TEXT NOT NULL, event TEXT NOT NULL, last_ts INTEGER NOT NULL, runs INTEGER NOT NULL, last_bytes INTEGER NOT NULL, PRIMARY KEY(member,event));
         INSERT INTO hook_runs VALUES('alice','PostToolUse',10,7,300);",
    );
    let old = &s.hook_runs("alice").unwrap()[0];
    assert_eq!(
        (
            old.runs,
            old.last_bytes,
            old.total_bytes,
            old.max_bytes,
            old.since_start
        ),
        (7, 300, 0, 0, 0)
    );
    let run = crate::store::HookEvent::new("alice", "PostToolUse", 50);
    s.record_hook_run(&run, 11).unwrap();
    let now = &s.hook_runs("alice").unwrap()[0];
    assert_eq!((now.runs, now.total_bytes, now.max_bytes), (8, 50, 50));
}

#[test]
fn a_version_40_database_gains_the_shown_table_and_keeps_its_cursors() {
    let seed = |s: &SqliteStore| {
        s.join("r", "alice", 1).unwrap();
        s.post(Seat::new("r", "bob"), "one", 2).unwrap();
        s.post(Seat::new("r", "bob"), "two", 3).unwrap();
        s.read(Seat::new("r", "alice"), true, 4).unwrap();
        s.post(Seat::new("r", "bob"), "three", 5).unwrap();
    };
    let (s, _db) = migrated_from("migrate-v40-read-shown", 40, seed, "DROP TABLE read_shown;");
    const { assert!(SCHEMA_VERSION >= 42) };
    let alice = || Seat::new("r", "alice");
    let unread = s.read(alice(), false, 6).unwrap();
    assert_eq!(unread.len(), 1, "the cursor survives");
    s.mark_shown(alice(), crate::store::Shown::Read, &[Seq(3)], 7)
        .unwrap();
    assert!(s.read(alice(), false, 8).unwrap().is_empty());
}

/// Alice joins `r` and posts `text` there.
fn joined_and_posted(s: &SqliteStore, text: &str) {
    s.join("r", "alice", 1).unwrap();
    s.post(Seat::new("r", "alice"), text, 2).unwrap();
}

#[test]
fn a_version_41_database_gains_the_machine_checkpoint_tables_and_keeps_its_data() {
    let (s, _db) = migrated_from(
        "migrate-v41-machine-checkpoint",
        41,
        |s| joined_and_posted(s, "working: x"),
        "DROP TABLE member_trail; DROP TABLE machine_checkpoints; DROP TABLE machine_checkpoint_events;",
    );
    const { assert!(SCHEMA_VERSION >= 42) };
    assert_tables(
        &s,
        &[
            "member_trail",
            "machine_checkpoints",
            "machine_checkpoint_events",
        ],
    );
    assert!(
        s.machine_checkpoints("r").unwrap().is_empty(),
        "starts empty"
    );
    let replaced = s
        .put_machine_checkpoint(("r", "alice"), "turn ended", false, 3)
        .unwrap();
    assert!(!replaced);
    assert_eq!(s.machine_checkpoints("r").unwrap().len(), 1);
}

#[test]
fn a_version_42_database_gains_the_machine_status_counts_and_keeps_its_data() {
    let (s, _db) = migrated_from(
        "migrate-v42-machine-status",
        42,
        |s| joined_and_posted(s, "working: x"),
        "DROP TABLE machine_status_events;",
    );
    assert_eq!(SCHEMA_VERSION, 62);
    let columns: String = s
        .conn
        .query_row(
            "SELECT group_concat(name) FROM pragma_table_info('machine_status_events')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        columns, "id,ts,room,class",
        "a time, a room and a class word"
    );
    let put = s.put_machine_status(
        Seat::new("r", "alice"),
        ("working (auto)", "working"),
        &["working (auto)"],
        (3, 60),
    );
    assert!(put.unwrap());
}

#[test]
fn a_version_43_database_gains_the_ask_routing_tables_and_keeps_its_data() {
    let (s, _db) = migrated_from(
        "migrate-v43-ask-routing",
        43,
        |s| joined_and_posted(s, "seeking: x"),
        "DROP TABLE ask_routes; DROP TABLE ask_route_events;",
    );
    assert_eq!(version(&s), SCHEMA_VERSION);
    assert_tables(&s, &["ask_routes", "ask_route_events"]);
    assert!(s.ask_routes("r").unwrap().is_empty(), "starts empty");
    assert!(s.route_ask("r", 1, &[], 3).unwrap());
    assert_eq!(s.open_asks("r", 4).unwrap().len(), 1, "the ask survives");
}

#[test]
fn a_version_44_database_gains_the_claim_lapses_table_empty_and_keeps_its_data() {
    let seed = |s: &SqliteStore| {
        joined_and_posted(s, "hello");
        an_old_claim(s, 3);
    };
    let (s, _db) = migrated_from(
        "migrate-v44-claim-lapses",
        44,
        seed,
        "DROP TABLE claim_lapses;",
    );
    assert_eq!(version(&s), SCHEMA_VERSION);
    assert_eq!(
        count(&s, "SELECT COUNT(*) FROM claim_lapses"),
        0,
        "starts empty"
    );
    assert_eq!(s.claims("r", 4).unwrap()[0].path, "old.rs", "rows kept");
    assert_eq!(s.tail("r", 0, 10).unwrap().len(), 1, "messages kept");
    // the old claim lapses into the new table
    s.claim(&ClaimRequest::new(("r", "carol"), "x", 50_000, ""), 700)
        .unwrap();
    let lapsed = s.lapsed_claims("r", 701, (600, 20)).unwrap();
    assert_eq!(lapsed.len(), 1);
    assert_eq!(lapsed[0].0, "old.rs");
}

#[test]
fn a_version_47_database_gains_done_ts_empty_and_starts_recording_a_done() {
    let seed = |s: &SqliteStore| {
        s.join("r", "bob", 1).unwrap();
        s.set_status(Seat::new("r", "bob"), "done: x", 5).unwrap();
    };
    let (s, _db) = migrated_from(
        "migrate-v47-done-ts",
        47,
        seed,
        "ALTER TABLE members DROP COLUMN done_ts;",
    );
    assert_eq!(version(&s), SCHEMA_VERSION);
    let bob = s
        .members("r")
        .unwrap()
        .into_iter()
        .find(|m| m.name == "bob")
        .unwrap();
    assert_eq!(bob.status.as_deref(), Some("done: x"), "the status is kept");
    let done_ts = |s: &SqliteStore| count(s, "SELECT done_ts FROM members WHERE name='bob'");
    assert_eq!(done_ts(&s), 0, "an old row has no done time: unknown");
    s.set_status(Seat::new("r", "bob"), "working: y", 7)
        .unwrap();
    assert_eq!(done_ts(&s), 0, "a status that is not a done records none");
    s.set_status(Seat::new("r", "bob"), "done: z", 9).unwrap();
    assert_eq!(done_ts(&s), 9, "a done is recorded from now on");
}

#[test]
fn a_version_48_database_gains_the_note_fingerprints_empty_and_starts_remembering() {
    use crate::store::NoteKind;
    let (s, _db) = migrated_from(
        "migrate-v48-note-fp",
        48,
        |s| s.join("r", "bob", 1).unwrap(),
        "ALTER TABLE members DROP COLUMN notes_fp; ALTER TABLE members DROP COLUMN refused_fp;",
    );
    assert_eq!(version(&s), SCHEMA_VERSION);
    let seat = Seat::new("r", "bob");
    assert!(s.note_due(seat, NoteKind::Asks, 7, false).unwrap(), "first");
    assert!(!s.note_due(seat, NoteKind::Asks, 7, false).unwrap(), "same");
    assert!(
        s.note_due(seat, NoteKind::Refused, 7, false).unwrap(),
        "kinds are kept apart"
    );
    assert!(
        s.note_due(seat, NoteKind::Asks, 8, false).unwrap(),
        "changed"
    );
    assert!(s.note_due(seat, NoteKind::Asks, 8, true).unwrap(), "forced");
    assert!(!s.note_due(seat, NoteKind::Asks, 0, false).unwrap(), "none");
    assert!(s.note_due(seat, NoteKind::Asks, 8, false).unwrap(), "back");
}

#[test]
fn a_version_49_database_keeps_its_release_notes_which_read_as_unattributed() {
    let (s, _db) = migrated_from(
        "migrate-v49-note-attribution",
        49,
        |s| {
            s.conn
                .execute(
                    "INSERT INTO claim_notes(room,path,owner,note,ts) VALUES('r','pr:7','bob','merged',5)",
                    [],
                )
                .unwrap();
        },
        "ALTER TABLE claim_notes DROP COLUMN attribution;",
    );
    assert_eq!(version(&s), SCHEMA_VERSION);
    let old = s.last_release("r", "pr:7").unwrap().unwrap();
    assert_eq!(
        (old.owner.as_str(), old.note.as_str(), old.ts),
        ("bob", "merged", 5),
        "the note is kept"
    );
    assert_eq!(
        old.attribution,
        Attribution::Unattributed,
        "nothing recorded how it was released, so it is not proof"
    );
}

#[test]
fn a_version_50_database_gains_the_refusals_member_index_and_keeps_its_refusals() {
    let (s, _db) = migrated_from(
        "migrate-v50-refusals-member-ts",
        50,
        |s| {
            s.conn
                .execute(
                    "INSERT INTO refusals(ts,member,room,operation,rule) VALUES(5,'bob','r','post','scrub')",
                    [],
                )
                .unwrap();
        },
        "DROP INDEX refusals_member_ts;",
    );
    assert_eq!(version(&s), SCHEMA_VERSION);
    assert_eq!(objects_named(&s, "index", "refusals_member_ts"), 1);
    let rules = s.refusal_rules_since("bob", 0).unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].0, "scrub");
}

#[test]
fn migrate_v51_adds_the_seats_table_and_changes_no_row() {
    let (s, _db) = migrated_from(
        "migrate-v51-seats",
        51,
        |s| {
            s.write(
                "INSERT INTO sessions(session_id,member,ts) VALUES('s1','alice',1)",
                [],
            )
            .unwrap();
        },
        "DROP TABLE seats;",
    );
    assert_eq!(objects_named(&s, "table", "seats"), 1);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM seats"), 0);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM sessions"), 1);
}

#[test]
fn migrate_v52_adds_the_delivery_attempts_table_and_changes_no_row() {
    let (s, _db) = migrated_from(
        "migrate-v52-delivery",
        52,
        |s| {
            s.write(
                "INSERT INTO sessions(session_id,member,ts) VALUES('s1','alice',1)",
                [],
            )
            .unwrap();
        },
        "DROP TABLE delivery_attempts;",
    );
    assert_eq!(objects_named(&s, "table", "delivery_attempts"), 1);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM delivery_attempts"), 0);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM sessions"), 1);
}

#[test]
fn migrate_v53_adds_the_store_generation_table_at_zero_and_changes_no_row() {
    let (s, _db) = migrated_from(
        "migrate-v53-generation",
        53,
        |s| {
            s.write(
                "INSERT INTO sessions(session_id,member,ts) VALUES('s1','alice',1)",
                [],
            )
            .unwrap();
        },
        "DROP TABLE store_generation;",
    );
    assert_eq!(objects_named(&s, "table", "store_generation"), 1);
    assert_eq!(s.generation().unwrap(), 0);
    assert_eq!(count(&s, "SELECT COUNT(*) FROM sessions"), 1);
}

#[test]
fn migrate_v54_adds_the_seats_forward_column_at_minus_one_and_keeps_every_seat() {
    let (s, _db) = migrated_from(
        "migrate-v54-seat-forward",
        54,
        |s| {
            s.write(
                "INSERT INTO seats(name,kind,holder_session,epoch,created) VALUES('landing','persistent','s1',2,1)",
                [],
            )
            .unwrap();
        },
        "ALTER TABLE seats DROP COLUMN forward;",
    );
    let (holder, forward): (String, i64) = s
        .conn
        .query_row(
            "SELECT holder_session,forward FROM seats WHERE name='landing'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((holder.as_str(), forward), ("s1", -1));
    // a second migration of the same store changes nothing
    super::super::schema::migrate_v54(&s.conn).unwrap();
}

#[test]
fn migrate_v55_records_which_claim_was_shown_and_announces_nothing_again() {
    let (s, _db) = migrated_from(
        "migrate-v55-shown-claim",
        55,
        |s| {
            s.write(
                "INSERT INTO claims(room,path,owner,member,reason,expires) VALUES('r','a','alice','alice','',9999),('r','b','alice','alice','',9999)",
                [],
            )
            .unwrap();
            // bob was shown `a` as it is, and `b` as it was before it was made again
            s.write(
                "INSERT INTO claims_seen(room,member,owner,path,expires) VALUES('r','bob','alice','a',9999),('r','bob','alice','b',50)",
                [],
            )
            .unwrap();
        },
        "ALTER TABLE claims_seen DROP COLUMN claim;",
    );
    assert_eq!(
        changes(&s, "r", "bob", 1),
        (vec![pair("alice", "b")], vec![])
    );
    // a second migration of the same store changes nothing
    super::super::schema::migrate_v55(&s.conn).unwrap();
    assert_eq!(changes(&s, "r", "bob", 2), (vec![], vec![]));
}

#[test]
fn a_version_56_database_gains_the_pr_claims_table_empty_and_records_a_later_claim() {
    let (s, _db) = migrated_from(
        "migrate-v56-pr-claims",
        56,
        |s| joined_and_posted(s, "hello"),
        "DROP TABLE pr_claims;",
    );
    assert_eq!(
        count(&s, "SELECT COUNT(*) FROM pr_claims"),
        0,
        "starts empty"
    );
    assert_eq!(s.tail("r", 0, 10).unwrap().len(), 1, "messages kept");
    s.claim(
        &ClaimRequest::new(("r", "carol"), "pr:7", 60, "add it"),
        700,
    )
    .unwrap();
    let kept = s.pr_claims("r").unwrap();
    assert_eq!(
        (kept[0].owner.as_str(), kept[0].since, kept[0].expires),
        ("carol", 700, 0)
    );
}

#[test]
fn a_version_59_database_keeps_the_words_of_its_ended_asks_apart() {
    let (s, _db) = migrated_from(
        "migrate-v59-settled-words",
        59,
        |s| {
            joined_and_posted(s, "seeking: a");
            s.post(Seat::new("r", "alice"), "closed #1 ok", 3).unwrap();
            s.post(Seat::new("r", "alice"), "seeking: b", 4).unwrap();
        },
        "DROP TABLE settled_words;",
    );
    let words: Vec<String> = s
        .open_ask_words("r")
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect();
    assert_eq!(words, ["seeking: b"]);
}

#[test]
fn a_version_60_database_notes_where_each_room_stood_and_records_later_claimers() {
    let (s, _db) = migrated_from(
        "migrate-v60-ask-claimants",
        60,
        |s| joined_and_posted(s, "seeking: decision: a"),
        "DROP TABLE ask_claimants; DROP TABLE ask_claim_cutoffs;",
    );
    assert_eq!(s.ask_claimants("r").unwrap().unrecorded_to, 1);
    s.claim(&ClaimRequest::new(("r", "carol"), "ask:2", 60, ""), 700)
        .unwrap();
    s.release("r", "carol", "ask:2").unwrap();
    let kept = s.ask_claimants("r").unwrap().claims;
    assert_eq!(kept, [(2, "carol".to_string(), 700)]);
}

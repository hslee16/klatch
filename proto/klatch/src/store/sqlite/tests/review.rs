//! The review queue (#48): a post that needs review waits here until a judge returns a verdict.

use super::super::review::{
    NOTICE_SQL, PENDING_TAIL, UNAPPLIED_TAIL, WAITING_COUNT_SQL, WAITING_SAME_SQL,
    pending_after_tail, review_select,
};
use super::*;
use crate::store::{NewReview, ReviewResolution};

fn item<'a>(room: &'a str, seq: i64) -> NewReview<'a> {
    NewReview::new(room, seq, "public", "crosses to public")
}

/// A database created now, whose queue is then rewritten by `sql` (an older shape), and opened again to migrate.
fn migrated_from(name: &str, sql: &str) -> SqliteStore {
    let path = temp_db(name);
    drop(SqliteStore::open(&path, &crate::store::insecure_test_key()).unwrap());
    keyed(&path).execute_batch(sql).unwrap();
    SqliteStore::open(&path, &crate::store::insecure_test_key()).unwrap()
}

/// How many of the named indexes the database has.
fn indexes_present(s: &SqliteStore, names: &str) -> i64 {
    let sql =
        format!("SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name IN ({names})");
    s.conn.query_row(&sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn a_database_from_before_the_queue_gains_the_table() {
    let s = migrated_from(
        "review-migrate",
        "DROP TABLE review_queue; PRAGMA user_version = 22;",
    );
    assert!(s.pending_reviews(10).unwrap().is_empty());
    s.enqueue_review(&item("r", 1), 1).unwrap();
}

#[test]
fn a_version_23_queue_gains_the_crossing_columns() {
    let s = migrated_from(
        "review-migrate-23",
        "DROP TABLE review_queue; CREATE TABLE review_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, seq INTEGER NOT NULL, to_label TEXT NOT NULL, reason TEXT NOT NULL, ts INTEGER NOT NULL, verdict TEXT, detail TEXT, resolved INTEGER); INSERT INTO review_queue(room,seq,to_label,reason,ts) VALUES('r',1,'public','old',1); PRAGMA user_version = 23;",
    );
    let q = &s.pending_reviews(10).unwrap()[0];
    assert_eq!((q.reason.as_str(), q.to_room.as_str()), ("old", ""));
}

#[test]
fn a_version_33_queue_gains_told_and_old_outcomes_are_not_told_again() {
    let s = migrated_from(
        "review-migrate-33",
        "DROP TABLE review_queue; CREATE TABLE review_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, seq INTEGER NOT NULL, to_label TEXT NOT NULL, reason TEXT NOT NULL, ts INTEGER NOT NULL, verdict TEXT, detail TEXT, resolved INTEGER, to_room TEXT NOT NULL DEFAULT '', requester TEXT NOT NULL DEFAULT '', redacted TEXT NOT NULL DEFAULT '', applied TEXT NOT NULL DEFAULT ''); INSERT INTO review_queue(room,seq,to_label,reason,ts,to_room,requester,verdict,applied) VALUES('v',1,'public','crossing',1,'o','alice','allow','released'); INSERT INTO review_queue(room,seq,to_label,reason,ts,to_room,requester) VALUES('v',2,'public','crossing',2,'o','alice'); PRAGMA user_version = 33;",
    );
    let told = s.crossing_notices("v", "alice").unwrap();
    assert_eq!(told.len(), 1, "only the waiting row has news: {told:?}");
    assert_eq!(told[0].seq, 2);
    assert!(s.crossing_notices("v", "alice").unwrap().is_empty());
}

#[test]
fn concurrent_connections_of_one_requester_cannot_exceed_the_cap() {
    // #1736: the count and the insert are one transaction, so exactly `cap` of the racing connections are accepted
    const CAP: usize = 5;
    for round in 0..10 {
        let path = temp_db(&format!("cap-race{round}"));
        let key = crate::store::insecure_test_key;
        drop(SqliteStore::open(&path, &key()).unwrap());
        let gate = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8i64)
            .map(|t| {
                let (path, gate) = (path.to_path_buf(), gate.clone());
                std::thread::spawn(move || {
                    let s = SqliteStore::open(&path, &key()).unwrap();
                    let it =
                        NewReview::new("r", t + 1, "public", "crossing").crossing("open", "alice");
                    gate.wait();
                    s.enqueue_review_capped(&it, 1, CAP, usize::MAX)
                        .unwrap()
                        .is_some()
                })
            })
            .collect();
        let accepted = handles
            .into_iter()
            .filter(|_| true)
            .map(|h| h.join().unwrap())
            .filter(|ok| *ok)
            .count();
        let s = SqliteStore::open(&path, &key()).unwrap();
        assert_eq!(
            (accepted, s.waiting_crossings_of("alice").unwrap()),
            (CAP, CAP),
            "round {round}"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }
}

use rusqlite::types::Value as Sql;

/// The query plan of `sql` with the given parameters bound (text where the column is text), one line per step.
fn plan_of(c: &Connection, sql: &str, params: Vec<Sql>) -> String {
    let mut stmt = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let rows: Vec<String> = stmt
        .query_map(rusqlite::params_from_iter(params), |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    rows.join(" | ")
}

/// Whether the plan searches the index called exactly `name` (not another whose name starts with it).
fn uses_index(plan: &str, name: &str) -> bool {
    plan.split(" | ").any(|step| {
        step.split("INDEX ")
            .nth(1)
            .and_then(|rest| rest.split([' ', '(']).next())
            == Some(name)
    })
}

fn text(s: &str) -> Sql {
    Sql::Text(s.into())
}

/// The databases every plan test runs on: a fresh one, and ones migrated from the first version and from the version
/// just before the current one, so an index that only a migration gets wrong (#1780) fails its plan test.
fn plan_databases() -> Vec<(String, Connection)> {
    use super::super::schema::{MIGRATIONS, SCHEMA, migrate};
    let fresh = Connection::open_in_memory().unwrap();
    fresh.execute_batch(SCHEMA).unwrap();
    let mut all = vec![("fresh".to_string(), fresh)];
    for from in [0, MIGRATIONS.len() - 1] {
        let c = super::migration_property::database_at(from);
        migrate(&c, from as i64).unwrap();
        all.push((format!("migrated from version {from}"), c));
    }
    all
}

#[test]
fn the_dedupe_and_cap_lookups_of_an_enqueue_search_an_index_and_never_scan_the_queue() {
    for (db, c) in plan_databases() {
        let same = vec![
            text("r"),
            Sql::Integer(1),
            text("public"),
            text("alice"),
            text("open"),
        ];
        for (what, sql, params) in [
            ("dedupe", WAITING_SAME_SQL, same),
            ("count", WAITING_COUNT_SQL, vec![text("alice")]),
        ] {
            let plan = plan_of(&c, sql, params);
            assert!(
                uses_index(&plan, "review_queue_waiting_requester"),
                "{db}, {what}: {plan}"
            );
            assert!(!plan.contains("SCAN"), "{db}, {what}: {plan}");
        }
    }
}

#[test]
fn the_pages_of_the_waiting_queue_search_the_waiting_index_and_never_walk_resolved_items() {
    for (db, c) in plan_databases() {
        for (what, tail) in [
            ("first page", PENDING_TAIL.to_string()),
            ("later page", pending_after_tail(7)),
        ] {
            let plan = plan_of(&c, &review_select(&tail), vec![Sql::Integer(10)]);
            assert!(
                uses_index(&plan, "review_queue_waiting"),
                "{db}, {what}: {plan}"
            );
            assert!(
                !plan.contains("TEMP B-TREE"),
                "{db}, {what}: sorted from the index: {plan}"
            );
        }
    }
}

#[test]
fn the_release_drain_and_the_board_digest_read_the_queue_through_an_index() {
    for (db, c) in plan_databases() {
        let drain = plan_of(&c, &review_select(UNAPPLIED_TAIL), vec![Sql::Integer(10)]);
        assert!(
            uses_index(&drain, "review_queue_unapplied"),
            "{db}, unapplied: {drain}"
        );
        assert!(!drain.contains("TEMP B-TREE"), "{db}: {drain}");
        let notices = plan_of(&c, NOTICE_SQL, vec![text("v"), text("alice")]);
        assert!(
            uses_index(&notices, "review_queue_untold"),
            "{db}, notices: {notices}"
        );
        assert!(!notices.contains("SCAN"), "{db}, notices: {notices}");
        assert!(!notices.contains("TEMP B-TREE"), "{db}: {notices}");
    }
}

#[test]
fn a_database_from_before_the_review_indexes_gains_them_and_keeps_its_queue() {
    let path = temp_db("review-migrate-indexes");
    {
        let s = SqliteStore::open(&path, &crate::store::insecure_test_key()).unwrap();
        s.enqueue_review(
            &NewReview::new("v", 1, "public", "crossing").crossing("open", "alice"),
            5,
        )
        .unwrap();
        s.conn
            .execute_batch(
                "DROP INDEX review_queue_waiting_requester; DROP INDEX review_queue_waiting; PRAGMA user_version = 45;",
            )
            .unwrap();
    }
    let s = SqliteStore::open(&path, &crate::store::insecure_test_key()).unwrap();
    let both = indexes_present(
        &s,
        "'review_queue_waiting_requester','review_queue_waiting'",
    );
    assert_eq!(both, 2);
    assert_eq!(s.waiting_crossings_of("alice").unwrap(), 1);
    assert_eq!(s.pending_reviews(10).unwrap().len(), 1);
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

#[test]
fn a_version_46_database_gains_the_drain_and_notice_indexes_and_keeps_its_queue() {
    let path = temp_db("review-migrate-indexes-46");
    {
        let s = SqliteStore::open(&path, &crate::store::insecure_test_key()).unwrap();
        let id = s
            .enqueue_review(
                &NewReview::new("v", 1, "public", "crossing").crossing("open", "alice"),
                5,
            )
            .unwrap();
        s.resolve_review(&ReviewResolution::new(id, "allow", ""), 6)
            .unwrap();
        s.conn
            .execute_batch(
                "DROP INDEX review_queue_unapplied; DROP INDEX review_queue_untold; PRAGMA user_version = 46;",
            )
            .unwrap();
    }
    let s = SqliteStore::open(&path, &crate::store::insecure_test_key()).unwrap();
    let both = indexes_present(&s, "'review_queue_unapplied','review_queue_untold'");
    assert_eq!(both, 2);
    assert_eq!(s.unapplied_reviews(10).unwrap().len(), 1);
    assert_eq!(s.crossing_notices("v", "alice").unwrap().len(), 1);
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

#[test]
fn the_indexes_return_the_same_rows_as_the_predicates_they_serve() {
    let s = store();
    let q = |seq: i64, who: &str| {
        s.enqueue_review(
            &NewReview::new("v", seq, "public", "crossing").crossing("open", who),
            5,
        )
        .unwrap()
    };
    let (a, b, c) = (q(1, "alice"), q(2, "alice"), q(3, "bob"));
    s.resolve_review(&ReviewResolution::new(a, "allow", ""), 6)
        .unwrap();
    s.resolve_review(&ReviewResolution::new(b, "deny", "no"), 6)
        .unwrap();
    assert_eq!(
        s.unapplied_reviews(10)
            .unwrap()
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        vec![a]
    );
    s.mark_review_applied(a, "released").unwrap();
    assert!(s.unapplied_reviews(10).unwrap().is_empty());
    let first: Vec<i64> = s
        .crossing_notices("v", "alice")
        .unwrap()
        .iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(first, vec![a, b], "the outcome notices of alice");
    assert!(
        s.crossing_notices("v", "alice").unwrap().is_empty(),
        "told once"
    );
    assert_eq!(
        s.crossing_notices("v", "bob")
            .unwrap()
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        vec![c]
    );
}

/// The rows of `sql` with the given parameters, each as printable values.
fn rows_of(c: &Connection, sql: &str, params: Vec<Sql>) -> Vec<Vec<String>> {
    let mut stmt = c.prepare(sql).unwrap();
    let n = stmt.column_count();
    stmt.query_map(rusqlite::params_from_iter(params), |r| {
        (0..n)
            .map(|i| r.get::<_, Sql>(i).map(|v| format!("{v:?}")))
            .collect()
    })
    .unwrap()
    .map(|r| r.unwrap())
    .collect()
}

const WHO: [&str; 3] = ["alice", "bob", "carol"];
const ROOMS: [&str; 2] = ["open", "other"];
const LABELS: [&str; 2] = ["public", "internal"];
const QUEUE_ROOMS: [&str; 2] = ["v", "w"];

/// The statement with the planner forbidden every index, so it answers by the predicate's own meaning.
fn unindexed(sql: &str) -> String {
    sql.replacen("FROM review_queue", "FROM review_queue NOT INDEXED", 1)
}

/// A random sequence of queue operations, drawn the same way for every step.
struct Ops<'a> {
    tc: &'a hegel::TestCase,
    s: &'a SqliteStore,
    /// The highest id enqueued so far.
    top: i64,
}

impl Ops<'_> {
    fn pick(&self, n: u8) -> usize {
        use hegel::generators as gs;
        self.tc.draw(gs::integers::<u8>().max_value(n - 1)) as usize
    }

    fn step(&mut self, now: i64) {
        match self.pick(6) {
            0 | 1 => self.enqueue(now),
            2 => self.resolve(now),
            3 => self.apply(),
            4 => self.tell(),
            _ => self.enqueue_capped(now),
        }
    }

    fn enqueue(&mut self, now: i64) {
        let (seq, label) = (1 + self.pick(4) as i64, LABELS[self.pick(2)]);
        let item = NewReview::new(QUEUE_ROOMS[self.pick(2)], seq, label, "r");
        let item = if self.pick(4) == 0 {
            item
        } else {
            item.crossing(ROOMS[self.pick(2)], WHO[self.pick(3)])
        };
        self.top = self.top.max(self.s.enqueue_review(&item, now).unwrap());
    }

    fn resolve(&self, now: i64) {
        let verdict = ["allow", "redact", "deny"][self.pick(3)];
        let id = 1 + self.pick(12) as i64;
        self.s
            .resolve_review(&ReviewResolution::new(id, verdict, ""), now)
            .unwrap();
    }

    fn apply(&self) {
        let (id, outcome) = (
            1 + self.pick(12) as i64,
            ["released", "blocked"][self.pick(2)],
        );
        self.s.mark_review_applied(id, outcome).unwrap();
    }

    fn tell(&self) {
        let room = QUEUE_ROOMS[self.pick(2)];
        self.s.crossing_notices(room, WHO[self.pick(3)]).unwrap();
    }

    fn enqueue_capped(&self, now: i64) {
        let item = NewReview::new("v", 1 + self.pick(4) as i64, "public", "r")
            .crossing("open", WHO[self.pick(3)]);
        let cap = 1 + self.pick(3);
        self.s
            .enqueue_review_capped(&item, now, cap, usize::MAX)
            .unwrap();
    }

    /// Every indexed read of the queue with every parameter set worth trying.
    fn reads(&self) -> Vec<(String, Vec<Sql>)> {
        let limit = || vec![Sql::Integer(100)];
        let mut reads = vec![
            (review_select(PENDING_TAIL), limit()),
            (review_select(&pending_after_tail(self.top / 2)), limit()),
            (review_select(UNAPPLIED_TAIL), limit()),
        ];
        for who in WHO {
            reads.push((WAITING_COUNT_SQL.into(), vec![text(who)]));
            for room in QUEUE_ROOMS {
                reads.push((NOTICE_SQL.into(), vec![text(room), text(who)]));
                reads.extend(waiting_same_reads(room, who));
            }
        }
        reads
    }
}

/// The `WAITING_SAME_SQL` read for every sequence, label and target room of one requester in one room.
fn waiting_same_reads(room: &str, who: &str) -> Vec<(String, Vec<Sql>)> {
    let mut reads = Vec::new();
    for seq in 1..=4 {
        for label in LABELS {
            for to in ROOMS {
                let params = vec![
                    text(room),
                    Sql::Integer(seq),
                    text(label),
                    text(who),
                    text(to),
                ];
                reads.push((WAITING_SAME_SQL.into(), params));
            }
        }
    }
    reads
}

/// Every indexed read of the queue gives the rows a table scan gives, after any mix of enqueues, verdicts, applications
/// and notices (#1785). `NOT INDEXED` forbids the planner every index, so the comparison is the indexed answer against
/// the predicate's own meaning. The plan tests show an index is used; this shows that using it changes no answer.
#[hegel::test]
fn the_indexed_reads_of_the_queue_agree_with_a_scan_after_any_sequence_of_operations(
    tc: hegel::TestCase,
) {
    use hegel::generators as gs;
    let s = store();
    // the scan side really is a scan, or the comparison compares an index with itself
    let scan = plan_of(&s.conn, &unindexed(NOTICE_SQL), vec![text("v"), text("a")]);
    assert!(
        scan.contains("SCAN review_queue") && !scan.contains("INDEX review_queue_"),
        "{scan}"
    );
    let mut ops = Ops {
        tc: &tc,
        s: &s,
        top: 0,
    };
    for step in 0..tc.draw(gs::integers::<u8>().max_value(30)) {
        ops.step(10 + step as i64);
        for (sql, params) in ops.reads() {
            assert_eq!(
                rows_of(&s.conn, &sql, params.clone()),
                rows_of(&s.conn, &unindexed(&sql), params),
                "an indexed read gave other rows than a scan: {sql}"
            );
        }
    }
}

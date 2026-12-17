//! `words` reads the protocol messages of a room through an index on their leading characters, not every message of
//! the room (#2973).

use super::*;
use crate::domain::{ASK_WORDS, BOARD_WORDS, QUESTION_WORDS, TASK_WORDS};
use crate::keys::Key;
use crate::store::Seat;
use rusqlite::StatementStatus;

const CHATTER: usize = 3000;

fn say(s: &SqliteStore, body: &str, now: i64) {
    let at = Seat {
        room: "r",
        member: "a",
    };
    s.post(at, body, now).unwrap();
}

fn busy_room(s: &SqliteStore) {
    s.conn.execute_batch("BEGIN").unwrap();
    for i in 0..CHATTER {
        s.conn
            .execute(
                "INSERT INTO messages(room,seq,mid,sender,body,ts) VALUES('r',?1,?2,'a',?3,1)",
                rusqlite::params![i as i64 + 1, format!("m{i}"), format!("just talking {i}")],
            )
            .unwrap();
    }
    s.conn.execute_batch("COMMIT").unwrap();
    say(s, "seeking: a reviewer", 2);
    say(s, "answer to #3001: done", 3);
}

/// The virtual machine steps the `words` statement takes, and the rows it returns.
fn cost(s: &SqliteStore, prefixes: &[&str], held: &[String]) -> (i32, usize) {
    let (sql, args) = s.words_sql("r", prefixes, held);
    let mut st = s.conn.prepare(&sql).unwrap();
    let n = st
        .query_map(rusqlite::params_from_iter(args), |_| Ok(()))
        .unwrap()
        .count();
    (st.get_status(StatementStatus::VmStep), n)
}

fn plan(s: &SqliteStore, prefixes: &[&str], held: &[String]) -> String {
    let (sql, args) = s.words_sql("r", prefixes, held);
    let mut st = s
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap();
    st.query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect::<Vec<_>>()
        .join("; ")
}

#[test]
fn the_words_of_a_busy_room_are_found_without_reading_its_chatter() {
    let s = store();
    busy_room(&s);
    let (steps, found) = cost(&s, &ASK_WORDS, &[]);
    assert_eq!(found, 2);
    assert!(
        steps < 1000,
        "{steps} steps for {CHATTER} messages of chatter"
    );
}

#[test]
fn every_word_list_is_planned_on_the_index_with_and_without_label_keys() {
    let s = store();
    let held = ["secret".to_string(), "internal".to_string()];
    for words in [
        &ASK_WORDS[..],
        &QUESTION_WORDS[..],
        &TASK_WORDS[..],
        &BOARD_WORDS[..],
        &["need-info #"][..],
        &["pr:"][..],
    ] {
        for held in [&[][..], &held[..]] {
            let p = plan(&s, words, held);
            assert!(p.contains("messages_room_head"), "{words:?} {held:?}: {p}");
        }
    }
}

#[test]
fn a_word_shorter_than_the_indexed_head_is_still_found() {
    let s = store();
    say(&s, "% done", 1);
    say(&s, "talk", 2);
    assert_eq!(s.words("r", &["%"]).unwrap().len(), 1);
}

#[test]
fn a_store_from_before_the_index_gets_it_at_the_next_open_and_keeps_its_schema_version() {
    let d = crate::store::test_dir::TestDir::new("words-index");
    let path = d.join("k.db");
    let key = Key::from_bytes([7; 32]);
    let version = |s: &SqliteStore| -> i64 {
        s.conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    };
    let before = {
        let s = SqliteStore::open(&path, &key).unwrap();
        say(&s, "seeking: old", 1);
        s.conn
            .execute_batch("DROP INDEX IF EXISTS messages_room_head")
            .unwrap();
        version(&s)
    };
    let s = SqliteStore::open(&path, &key).unwrap();
    assert_eq!(version(&s), before);
    assert!(plan(&s, &ASK_WORDS, &[]).contains("messages_room_head"));
    assert_eq!(s.words("r", &ASK_WORDS).unwrap().len(), 1);
}

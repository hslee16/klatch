//! `klatch question --ref KIND:VALUE` (#2767): a question points at things outside klatch exactly as an ask does
//! (#1318), with the same flags and the same checks. The refs are data beside the question, shown on `questions` and
//! `read`, never read from the text, and a dm question carries none.
mod common;

use common::*;

fn world() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h
}

#[test]
fn a_question_carries_refs_and_shows_them_on_the_list_and_on_read() {
    let h = world();
    let said = h.ok(
        "alice",
        &[
            "question",
            "--ref",
            "pr:o/r#12",
            "--ref-label",
            "the change",
            "--ref",
            "path:src/lib.rs:10-20",
            "lobby",
            "why",
            "this",
            "index?",
        ],
    );
    assert!(said.contains("2 refs"), "{said}");
    let list = h.ok("bob", &["questions", "lobby"]);
    assert!(list.contains("pr o/r#12"), "{list}");
    assert!(list.contains("the change"), "{list}");
    assert!(list.contains("path src/lib.rs:10-20"), "{list}");
    let read = h.ok("bob", &["read", "lobby"]);
    assert!(read.contains("question: why this index?"), "{read}");
    assert!(read.contains("pr o/r#12"), "{read}");
}

#[test]
fn a_ref_on_a_question_is_checked_like_one_on_an_ask_and_a_bad_one_posts_nothing() {
    let h = world();
    let bad = h.fail("alice", &["question", "--ref", "justtext", "lobby", "x"]);
    assert!(bad.contains("KIND:VALUE"), "{bad}");
    let stray = h.fail(
        "alice",
        &["question", "--ref-label", "orphan", "lobby", "x"],
    );
    assert!(stray.contains("--ref"), "{stray}");
    assert!(h.ok("bob", &["read", "lobby", "--peek"]).trim().is_empty());
}

#[test]
fn a_dm_question_carries_no_refs_and_says_so() {
    let h = world();
    let dm = h.fail("alice", &["question", "--ref", "pr:#1", "--dm", "bob", "x"]);
    assert!(dm.contains("--ref") && dm.contains("room question"), "{dm}");
}

#[test]
fn a_question_without_refs_shows_no_ref_lines_and_an_ask_keeps_its_own() {
    let h = world();
    h.ok("alice", &["question", "lobby", "plain", "question"]);
    h.ok(
        "alice",
        &["ask", "--ref", "pr:o/r#7", "lobby", "do: a thing"],
    );
    let list = h.ok("bob", &["questions", "lobby"]);
    assert!(!list.contains("pr o/r#7"), "{list}");
    let asks = h.ok("bob", &["asks", "lobby"]);
    assert!(asks.contains("pr o/r#7"), "{asks}");
}

#[test]
fn a_question_with_refs_is_answered_and_closed_like_any_other() {
    let h = world();
    let n = h
        .ok("alice", &["question", "--ref", "pr:#1", "lobby", "q?"])
        .split('#')
        .nth(1)
        .unwrap()
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .to_string();
    h.ok("bob", &["answer", "lobby", &n, "yes"]);
    assert!(
        h.ok("bob", &["questions", "lobby"])
            .contains("no open questions")
    );
}

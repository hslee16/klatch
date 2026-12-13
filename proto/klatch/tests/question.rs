//! `klatch question`, `klatch questions` and promotion (#2767): a light post kind apart from asks. A question wants an
//! answer and owes no deliverable: no claim, no lease, no count among the open asks.
mod common;

use common::*;

fn room_with_two(h: &Home) {
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
}

fn number_in(out: &str) -> String {
    out.split('#')
        .nth(1)
        .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
        .unwrap_or_else(|| panic!("no #N in {out}"))
        .to_string()
}

fn stderr_of(h: &Home, who: &str, args: &[&str]) -> String {
    String::from_utf8_lossy(&h.run(who, args).stderr).into_owned()
}

#[test]
fn a_question_is_posted_as_the_question_word_and_listed_apart_from_asks() {
    let h = Home::new();
    room_with_two(&h);
    let said = h.ok(
        "alice",
        &["question", "lobby", "which", "index", "is", "used"],
    );
    let n = number_in(&said);
    let read = h.ok("bob", &["read", "lobby"]);
    assert!(read.contains("question: which index is used"), "{read}");
    let list = h.ok("bob", &["questions", "lobby"]);
    assert!(list.contains(&format!("#{n} alice")), "{list}");
    assert!(h.ok("bob", &["asks", "lobby"]).trim().is_empty());
    let board = h.ok("bob", &["board", "lobby"]);
    assert!(board.contains("questions:"), "{board}");
    assert!(board.contains("no open asks"), "{board}");
}

#[test]
fn to_and_topic_ride_in_the_body_and_show_on_the_list() {
    let h = Home::new();
    room_with_two(&h);
    h.ok(
        "alice",
        &[
            "question", "--to", "bob", "--topic", "db", "lobby", "why", "b-tree",
        ],
    );
    let read = h.ok("bob", &["read", "lobby"]);
    assert!(
        read.contains("question: @bob topic:db why b-tree"),
        "{read}"
    );
    let list = h.ok("alice", &["questions", "lobby"]);
    assert!(list.contains("to bob topic db"), "{list}");
}

#[test]
fn bad_input_is_refused_and_posts_nothing() {
    let h = Home::new();
    room_with_two(&h);
    assert!(h.fail("alice", &["question", "lobby"]).contains("text"));
    assert!(h.fail("alice", &["question"]).contains("room"));
    assert!(
        h.fail("alice", &["question", "--topic", "Bad Topic", "lobby", "x"])
            .contains("topic")
    );
    assert!(
        h.fail("alice", &["question", "--to", "alice", "lobby", "x"])
            .contains("yourself")
    );
    assert!(
        h.ok("bob", &["questions", "lobby"])
            .contains("no open questions")
    );
}

#[test]
fn an_answer_ends_a_question_without_a_claim() {
    let h = Home::new();
    room_with_two(&h);
    let n = number_in(&h.ok("alice", &["question", "lobby", "which", "index?"]));
    let said = h.ok("bob", &["answer", "lobby", &n, "the", "b-tree"]);
    assert!(said.contains(&format!("answered question #{n}")), "{said}");
    let read = h.ok("alice", &["read", "lobby"]);
    assert!(
        read.contains(&format!("answer to #{n}: the b-tree")),
        "{read}"
    );
    assert!(
        h.ok("alice", &["questions", "lobby"])
            .contains("no open questions")
    );
    assert!(
        !h.ok("alice", &["claims", "lobby"])
            .contains(&format!("ask:{n}"))
    );
}

#[test]
fn the_asker_cannot_answer_its_own_question_and_the_asker_closes_it() {
    let h = Home::new();
    room_with_two(&h);
    let n = number_in(&h.ok("alice", &["question", "lobby", "which", "index?"]));
    assert!(
        h.fail("alice", &["answer", "lobby", &n, "me"])
            .contains("yours")
    );
    h.ok("alice", &["post", "lobby", &format!("closed #{n}")]);
    assert!(
        h.ok("bob", &["questions", "lobby"])
            .contains("no open questions")
    );
}

#[test]
fn answering_a_number_that_is_neither_says_so() {
    let h = Home::new();
    room_with_two(&h);
    assert!(
        h.fail("bob", &["answer", "lobby", "99", "x"])
            .contains("not an open ask")
    );
}

#[test]
fn the_asker_promotes_a_question_to_a_new_ask_and_it_leaves_the_open_questions() {
    let h = Home::new();
    room_with_two(&h);
    let q = number_in(&h.ok(
        "alice",
        &["question", "lobby", "who", "fixes", "the", "build?"],
    ));
    let said = h.ok(
        "alice",
        &[
            "ask",
            "--from-question",
            &q,
            "lobby",
            "overlap:",
            "fix",
            "the",
            "build",
        ],
    );
    let m = number_in(&said);
    assert_ne!(m, q);
    let read = h.ok("bob", &["read", "lobby"]);
    assert!(
        read.contains(&format!(
            "seeking: overlap: fix the build (from question #{q})"
        )),
        "{read}"
    );
    assert!(
        h.ok("bob", &["questions", "lobby"])
            .contains("no open questions")
    );
    let all = h.ok("bob", &["questions", "lobby", "--all"]);
    assert!(all.contains(&format!("promoted to ask #{m}")), "{all}");
    let again = h.fail("alice", &["ask", "--from-question", &q, "lobby", "x"]);
    assert!(
        again.contains(&format!("already promoted to ask #{m}")),
        "{again}"
    );
}

#[test]
fn the_addressee_may_promote_but_a_bystander_may_not() {
    let h = Home::new();
    room_with_two(&h);
    h.ok("carol", &["join", "lobby"]);
    let q = number_in(&h.ok(
        "alice",
        &["question", "--to", "bob", "lobby", "ship", "it?"],
    ));
    let refused = h.fail("carol", &["ask", "--from-question", &q, "lobby", "x"]);
    assert!(
        refused.contains("only the asker or the addressee"),
        "{refused}"
    );
    h.ok(
        "bob",
        &[
            "ask",
            "--from-question",
            &q,
            "lobby",
            "decision:",
            "ship",
            "it",
        ],
    );
    assert!(
        h.ok("alice", &["questions", "lobby"])
            .contains("no open questions")
    );
}

#[test]
fn promotion_without_text_uses_the_question_and_needs_an_open_question() {
    let h = Home::new();
    room_with_two(&h);
    let q = number_in(&h.ok("alice", &["question", "lobby", "fix", "the", "build?"]));
    h.ok("alice", &["ask", "--from-question", &q, "lobby"]);
    let read = h.ok("bob", &["read", "lobby"]);
    assert!(
        read.contains(&format!("seeking: fix the build? (from question #{q})")),
        "{read}"
    );
    assert!(
        h.fail("alice", &["ask", "--from-question", "99", "lobby", "x"])
            .contains("not an open question")
    );
}

#[test]
fn questions_are_not_counted_as_asks_in_the_digest_or_the_asks_list() {
    let h = Home::new();
    room_with_two(&h);
    h.ok("alice", &["question", "lobby", "which", "index?"]);
    let asks = h.ok("bob", &["asks", "lobby"]);
    assert!(!asks.contains("which index"), "{asks}");
}

#[test]
fn a_plain_request_for_work_gets_one_hint_and_a_second_within_five_minutes_none() {
    let h = Home::new();
    room_with_two(&h);
    let first = stderr_of(
        &h,
        "alice",
        &["post", "lobby", "please review the parser change"],
    );
    assert!(first.contains("klatch ask lobby"), "{first}");
    let second = stderr_of(
        &h,
        "alice",
        &["post", "lobby", "could you also look at the CI failure"],
    );
    assert!(!second.contains("klatch ask lobby"), "{second}");
    let chat = stderr_of(
        &h,
        "bob",
        &["post", "lobby", "the build is green again today"],
    );
    assert!(!chat.contains("reads as"), "{chat}");
}

#[test]
fn a_question_to_a_member_in_a_plain_post_gets_the_question_hint() {
    let h = Home::new();
    room_with_two(&h);
    let said = stderr_of(
        &h,
        "alice",
        &["post", "lobby", "@bob which index does the table use?"],
    );
    assert!(said.contains("klatch question lobby --to"), "{said}");
}

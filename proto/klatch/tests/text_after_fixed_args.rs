//! Everything after the fixed arguments of post, dm, ask, answer and status is text (#2388): a leading dash or a
//! `--word` in a message is text, flags go before the text, and a flag typed after the text is posted as words.
mod common;

use common::*;

fn world() -> Home {
    let h = Home::new();
    for m in ["alice", "bob"] {
        h.ok(m, &["join", "lobby"]);
    }
    h
}

fn lobby(h: &Home) -> String {
    h.ok("bob", &["read", "lobby"])
}

#[test]
fn post_text_starting_with_a_dash_is_text() {
    let h = world();
    h.ok("alice", &["post", "lobby", "- [x] merged 2325"]);
    assert!(lobby(&h).contains("- [x] merged 2325"));
}

#[test]
fn status_text_starting_with_an_arrow_is_text() {
    let h = world();
    h.ok("alice", &["status", "lobby", "-> reviewing"]);
    let who = h.ok("bob", &["who", "lobby"]);
    assert!(who.contains("-> reviewing"), "{who}");
}

#[test]
fn a_help_flag_in_the_text_is_posted_as_words() {
    let h = world();
    h.ok(
        "alice",
        &["post", "lobby", "see", "--help", "for", "the", "flag"],
    );
    assert!(lobby(&h).contains("see --help for the flag"));
}

#[test]
fn a_flag_before_the_text_still_works() {
    let h = world();
    h.ok("alice", &["post", "lobby", "--label", "public", "hello"]);
    assert!(lobby(&h).contains("hello"));
}

#[test]
fn a_flag_after_the_text_is_posted_as_words_with_no_label_change() {
    let h = world();
    h.ok(
        "alice",
        &["post", "lobby", "use", "--label", "public", "here"],
    );
    assert!(lobby(&h).contains("use --label public here"));
}

#[test]
fn a_lone_dash_still_reads_stdin_and_double_dash_still_works() {
    let h = world();
    let o = h.run_stdin("alice", &["post", "lobby", "-"], "from stdin\n");
    assert!(o.status.success());
    h.ok("alice", &["post", "lobby", "--", "after the separator"]);
    let r = lobby(&h);
    assert!(r.contains("from stdin"), "{r}");
    assert!(r.contains("after the separator"), "{r}");
}

#[test]
fn dm_ask_and_answer_text_may_start_with_a_dash() {
    let h = world();
    h.ok("alice", &["dm", "bob", "-- note to self"]);
    assert!(
        h.ok("bob", &["read", "dm.alice.bob"])
            .contains("-- note to self")
    );
    let said = h.ok("alice", &["ask", "lobby", "-x", "or", "-y", "better?"]);
    assert!(lobby(&h).contains("seeking: -x or -y better?"));
    let n: String = said
        .split('#')
        .nth(1)
        .unwrap()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    h.ok("bob", &["answer", "lobby", &n, "-y", "--fast"]);
    assert!(h.ok("alice", &["read", "lobby"]).contains("answer to #"));
}

#[test]
fn the_help_of_the_five_commands_says_flags_go_before_the_text() {
    let h = Home::new();
    for c in ["post", "dm", "ask", "answer", "status"] {
        let out = h.ok("alice", &[c, "--help"]);
        assert!(out.contains("Flags go before the text"), "{c}:\n{out}");
    }
}

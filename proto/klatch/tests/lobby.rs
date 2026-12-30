//! End-to-end tests: run the real binary against a throwaway KLATCH_HOME.
mod common;

use common::*;

#[test]
fn a_new_session_joins_the_default_lobby_at_session_start_and_nothing_else_does() {
    let h = Home::new();
    h.ok("old", &["join", "lobby"]);
    h.ok("fresh", &["hook", "--event", "UserPromptSubmit"]);
    h.ok("fresh", &["hook", "--event", "PostToolUse"]);
    assert!(
        !h.ok("old", &["who", "lobby"]).contains("fresh"),
        "joined outside session start"
    );
    h.ok("fresh", &["hook", "--event", "SessionStart"]);
    assert!(
        h.ok("old", &["who", "lobby"]).contains("fresh"),
        "did not join the default lobby"
    );
}

#[test]
fn a_joining_session_is_not_flooded_with_the_lobbys_history_but_sees_the_board() {
    let h = Home::new();
    h.ok("old", &["join", "lobby"]);
    h.ok("old", &["post", "lobby", "old chatter one"]);
    h.ok("old", &["post", "lobby", "seeking: a rare thing"]);
    h.ok("old", &["post", "lobby", "offering: text helpers"]);
    let start = h.ok("fresh", &["hook", "--event", "SessionStart"]);
    assert!(
        !start.contains("old chatter one"),
        "history flooded the new session: {start}"
    );
    assert!(
        start.contains("[briefing lobby]") && start.contains("a rare thing"),
        "no briefing: {start}"
    );
    assert!(start.contains("text helpers"), "{start}");
    h.ok("old", &["post", "lobby", "fresh news"]);
    let later = h.ok("fresh", &["hook", "--event", "PostToolUse"]);
    assert!(
        later.contains("fresh news") && !later.contains("old chatter one"),
        "got: {later}"
    );
}

#[test]
fn a_session_already_in_the_lobby_keeps_its_unread_messages_at_session_start() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["post", "lobby", "@alice while you were away"]);
    h.ok("bob", &["post", "lobby", "plain chatter nobody asked for"]);
    let before = h.ok("alice", &["read", "lobby", "--peek"]);
    let start = h.ok("alice", &["hook", "--event", "SessionStart"]);
    // what is addressed to the member is shown; the rest is counted (#1409) and stays unread
    assert!(
        start.contains("while you were away"),
        "a resumed session lost what was addressed to it: {start}"
    );
    assert!(!start.contains("plain chatter"), "{start}");
    assert!(
        start.contains("since you last read: 2 new in lobby, 1 for you"),
        "{start}"
    );
    assert_eq!(before, h.ok("alice", &["read", "lobby", "--peek"]));
}

#[test]
fn no_join_leaves_a_session_out_of_the_lobby() {
    let h = Home::new();
    h.ok("old", &["join", "lobby"]);
    h.ok("fresh", &["hook", "--event", "SessionStart", "--no-join"]);
    assert!(!h.ok("old", &["who", "lobby"]).contains("fresh"));
}

#[test]
fn init_writes_no_join_only_when_asked_and_asks_about_the_lobby() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    assert!(
        !hook_cmds(&Setup::read(&s.project_settings()), "SessionStart")[0].contains("--no-join")
    );
    let n = Setup::new();
    n.init(&["--scope", "project", "--yes", "--no-lobby"], "");
    assert!(
        hook_cmds(&Setup::read(&n.project_settings()), "SessionStart")[0].ends_with("--no-join")
    );
    let i = Setup::new();
    let o = i.init(&["--scope", "project", "--board", "elsewhere"], "n\ny\ny\n");
    assert!(
        out(&o).contains("Add each new session to the lobby?"),
        "no lobby question: {}",
        out(&o)
    );
    assert!(
        hook_cmds(&Setup::read(&i.project_settings()), "SessionStart")[0].ends_with("--no-join")
    );
}

#[test]
fn a_session_start_that_joins_shows_the_convention_once_with_the_binary_path() {
    let h = Home::new().with_store();
    let start = h.ok("fresh", &["hook", "--event", "SessionStart"]);
    assert!(
        start.contains("[klatch convention v7]"),
        "no convention: {start}"
    );
    assert!(
        // the binary as the safe text names it (#1814): `klatch`, `~/...` or the absolute path; model_bin_wiring.rs
        // pins which one
        start.contains("klatch --discover wait lobby"),
        "no command: {start}"
    );
    assert_eq!(start.matches("[klatch convention v7]").count(), 1);
    assert!(start.contains("seeking:") && start.contains("handoff:"));
    let again = h.ok("fresh", &["hook", "--event", "SessionStart"]);
    assert!(
        again.contains("[klatch convention v7]"),
        "a restarted session needs it too: {again}"
    );
}

#[test]
fn the_convention_is_not_shown_outside_session_start_or_to_a_session_that_stays_out() {
    let h = Home::new();
    assert!(
        !h.ok("a", &["hook", "--event", "UserPromptSubmit"])
            .contains("convention")
    );
    assert!(
        !h.ok("a", &["hook", "--event", "PostToolUse"])
            .contains("convention")
    );
    let out = h.ok("b", &["hook", "--event", "SessionStart", "--no-join"]);
    assert!(
        !out.contains("convention"),
        "shown to a session that stays out: {out}"
    );
}

#[test]
fn the_claim_that_closes_a_cycle_is_refused_as_a_deadlock_naming_who_yields() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("alice", &["claim", "r", "X.py"]);
    h.ok("bob", &["claim", "r", "Y.py"]);
    let first = h.fail("alice", &["claim", "r", "Y.py"]);
    assert!(!first.contains("deadlock"), "no cycle yet: {first}");
    let second = h.fail("bob", &["claim", "r", "X.py"]);
    assert!(
        second.contains("deadlock") && second.contains("you yield"),
        "got: {second}"
    );
    assert!(
        second.contains("alice"),
        "does not name the holder: {second}"
    );
    h.ok("bob", &["release", "r", "Y.py"]);
    h.ok("alice", &["claim", "r", "Y.py"]);
}

#[test]
fn a_release_note_reaches_a_member_who_saw_the_claim_and_the_next_claimant() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["claim", "lobby", "src/a.rs"]);
    let seen = h.ok("alice", &["hook", "--event", "PostToolUse"]);
    assert!(seen.contains("src/a.rs"), "{seen}");
    h.ok(
        "bob",
        &["release", "lobby", "src/a.rs", "--note", "rewrote parse()"],
    );
    let told = h.ok("alice", &["hook", "--event", "PostToolUse"]);
    assert!(
        told.contains("no longer holds src/a.rs: rewrote parse() (re-read it before you edit)"),
        "{told}"
    );
    let claimed = h.ok("carol", &["claim", "lobby", "src/a.rs"]);
    assert!(
        claimed.contains("last released by bob") && claimed.contains("rewrote parse()"),
        "{claimed}"
    );
    // a claim on a path nobody released with a note says nothing extra
    let plain = h.ok("carol", &["claim", "lobby", "other.rs"]);
    assert!(!plain.contains("last released"), "{plain}");
}

#[test]
fn admin_commands_refuse_without_a_real_terminal_and_change_nothing() {
    let h = Home::new();
    // a passphrase is set, so the refusal is for the missing terminal (#1233)
    h.set_passphrase();
    h.ok("alice", &["post", "lobby", "hello"]);
    for args in [
        vec!["admin", "pause"],
        vec!["admin", "close", "lobby"],
        vec!["admin", "remove", "alice", "--room", "lobby"],
        vec!["admin", "resume"],
        vec!["admin", "room-stale", "lobby", "120"],
        vec!["admin", "room-ask-lease", "lobby", "120"],
        vec!["admin", "room-ask-routing", "lobby", "off"],
        vec!["admin", "room-require", "lobby", "refuse:wake"],
        vec!["admin", "room-require", "lobby", "--off"],
    ] {
        let err = h.fail("alice", &args);
        // run by an agent (as here) it is refused for the session above it; run by a script, for having no terminal
        assert!(err.contains("real terminal"), "{args:?}: {err}");
    }
    h.ok("alice", &["post", "lobby", "still works"]);
    assert!(
        h.fail("alice", &["admin", "remove", "alice"])
            .contains("--room")
    );
}

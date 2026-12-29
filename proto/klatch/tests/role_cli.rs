//! The commands a role runs as itself (`klatch act` for the admin agent, `klatch review` for the reviewer), through
//! the binary: what each does and prints.

mod common;

use common::*;

fn home() -> Home {
    let h = Home::new().with_store();
    h.set_passphrase();
    h
}

fn human(h: &Home, args: &[&str]) {
    let run = h.admin(args, &[]);
    assert!(run.status.success(), "{args:?}: {}", run.text);
}

#[test]
fn the_admin_agent_closes_a_room_and_reads_the_audit_and_the_refusals() {
    let h = home();
    h.ok("alice", &["join", "r"]);
    human(&h, &["admin-agent", "boss"]);
    assert!(h.ok("boss", &["act", "close", "r"]).contains("done"));
    h.fail("alice", &["post", "r", "into a closed room"]);
    let audit = h.ok("boss", &["act", "audit"]);
    assert_has(&audit, &["admin-agent", "boss", "close"]);
    assert_lacks(&audit, &["rows hidden"]);
    assert_has(
        &h.ok("boss", &["act", "refusals"]),
        &["alice", "admin-close"],
    );
}

#[test]
fn the_reviewer_is_shown_the_waiting_text_and_records_a_verdict() {
    let h = home();
    h.ok("alice", &["join", "vault"]);
    human(&h, &["label", "vault", "private"]);
    human(&h, &["clear", "alice", "private"]);
    human(&h, &["clear", "rev", "private"]);
    human(&h, &["reviewer", "rev"]);
    h.ok("alice", &["post", "vault", "the plan is blue"]);
    h.ok("alice", &["join", "open"]);
    assert!(
        h.ok("rev", &["review", "next"])
            .contains("no review waiting")
    );
    let read = h.ok("alice", &["history", "vault"]);
    let line = read.lines().find(|l| l.contains("the plan is blue"));
    let seq: String = line
        .unwrap_or_else(|| panic!("{read}"))
        .trim_start_matches('[')
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    h.ok("alice", &["cross", "vault", &seq, "--to", "open"]);
    let item = h.ok("rev", &["review", "next"]);
    assert_has(
        &item,
        &["review 1\troom vault", "into room open", "the plan is blue"],
    );
    let said = h.ok("rev", &["review", "verdict", "1", "deny", "not", "this"]);
    assert!(said.contains("verdict recorded"), "{said}");
    assert!(
        h.ok("rev", &["review", "next"])
            .contains("no review waiting")
    );
}

//! `klatch stats --check` (#3068): a yes or no a loop can act on. Exit 0 with no finding, 1 with findings, 2 when the
//! check itself could not run. A finding names rules, rooms, members and numbers, never what anyone wrote.
mod common;

use common::*;

fn lab() -> Home {
    let h = Home::new().with_store();
    h.ok("worker", &["join", "lab"]);
    h.ok("boss", &["join", "lab"]);
    h
}

fn rules(h: &Home, text: &str) -> String {
    let path = h.0.join("rules");
    std::fs::write(&path, text).expect("write the rules");
    path.to_string_lossy().into_owned()
}

#[test]
fn a_quiet_room_has_no_finding_and_exits_zero() {
    let h = lab();
    let o = h.run("boss", &["stats", "lab", "--check"]);
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert!(o.stdout.is_empty(), "{o:?}");
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(said.contains("unanswered_secs=900"), "{said}");
}

#[test]
fn an_unanswered_ask_and_mention_exit_one_and_print_no_text() {
    let h = lab();
    h.ok("boss", &["ask", "lab", "review: SECRET-ASK"]);
    h.ok("boss", &["post", "lab", "@worker SECRET-MENTION"]);
    let file = rules(&h, "# zero trips at once\nunanswered_secs = 0\n");
    let o = h.run("boss", &["stats", "--check", "--rules", &file]);
    assert_eq!(o.status.code(), Some(1), "{o:?}");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("unanswered_ask room=lab ask=#"), "{out}");
    assert!(
        out.contains("unanswered_mention room=lab member=worker"),
        "{out}"
    );
    assert!(!out.contains("SECRET"), "{out}");
}

#[test]
fn a_bad_rules_file_exits_two_and_says_why() {
    let h = lab();
    for bad in [
        "run = 1\n",
        "unanswered_secs = $(id)\n",
        "unanswered_secs = 1\nunanswered_secs = 2\n",
    ] {
        let file = rules(&h, bad);
        let o = h.run("boss", &["stats", "lab", "--check", "--rules", &file]);
        assert_eq!(o.status.code(), Some(2), "{bad}: {o:?}");
        assert!(o.stdout.is_empty(), "{bad}: {o:?}");
    }
}

#[test]
fn a_room_that_cannot_be_read_is_not_a_clean_result() {
    let h = lab();
    let o = h.run("boss", &["stats", "nowhere", "--check"]);
    assert_eq!(o.status.code(), Some(2), "{o:?}");
}

#[test]
fn a_cap_lowered_under_the_held_prs_is_a_finding() {
    let h = lab();
    h.ok("worker", &["claim", "lab", "pr:1"]);
    h.ok("worker", &["claim", "lab", "pr:2"]);
    h.ok("worker", &["pr-cap", "lab", "1"]);
    let o = h.run("boss", &["stats", "lab", "--check"]);
    assert_eq!(o.status.code(), Some(1), "{o:?}");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("pr_cap room=lab open=2 cap=1"), "{out}");
}

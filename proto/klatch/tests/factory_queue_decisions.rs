//! The decisions and review queue conventions of FACTORY.md (#2004, #2008, epic #2010). No new surface: these tests pin
//! the behaviour the convention text relies on, including the gaps it lists (a worker can close its own `review:` ask,
//! and `merged: #N` from anyone hides a pull request).
mod common;
use common::*;
use std::path::PathBuf;
use std::process::Output;

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn issue(h: &Home, member: &str, extra: &[&str]) -> PathBuf {
    let out = h.0.join(format!("{member}.bundle"));
    let mut args = vec![
        "worker",
        "issue",
        member,
        "--clearance",
        "internal",
        "--out",
        out.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let o = h.launcher(&args);
    assert!(o.status.success(), "issue failed: {}", text(&o));
    out
}

/// A decision: `asker` asks, `answerer` answers, the asker closes it (`closed #N ok`).
fn decide(h: &Home, room: &str, asker: &str, answerer: &str, need: &str, answer: &str) {
    let o = h.ok(asker, &["ask", room, &format!("decision: {need}")]);
    let n = o
        .split('#')
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .unwrap()
        .to_string();
    h.ok(answerer, &["answer", room, &n, answer]);
    h.ok(asker, &["post", room, &format!("closed #{n} ok")]);
}

#[test]
fn an_answered_decision_ask_in_a_decisions_room_is_found_by_a_later_member() {
    let h = Home::new();
    decide(
        &h,
        "decisions.parser",
        "worker-1",
        "owner",
        "tabs or spaces in the parser line?",
        "spaces, two",
    );
    let found = h.ok("worker-2", &["find", "decisions.parser", "tabs or spaces"]);
    assert!(
        found.contains("answered by owner") && found.contains("spaces, two"),
        "{found}"
    );
    assert!(found.contains("closed ok"), "{found}");
}

#[test]
fn a_decisions_room_outside_any_run_survives_run_end_and_a_later_run_finds_the_answer() {
    let h = Home::new();
    assert!(h.launcher(&["run", "create", "one"]).status.success());
    h.ok("worker-1", &["post", "run.one.main", "working on a job"]);
    decide(
        &h,
        "decisions.parser",
        "worker-1",
        "owner",
        "tabs or spaces in the parser line?",
        "spaces, two",
    );
    assert!(h.launcher(&["run", "end", "one"]).status.success());
    // the run's room is gone, the decisions room is not
    assert!(
        h.fail("worker-1", &["post", "run.one.main", "late"])
            .contains("not open")
    );
    assert!(h.launcher(&["run", "create", "two"]).status.success());
    h.ok("worker-9", &["post", "run.two.main", "next job"]);
    let found = h.ok("worker-9", &["find", "decisions.parser", "tabs or spaces"]);
    assert!(found.contains("spaces, two"), "{found}");
}

#[test]
fn a_decision_asked_in_a_room_of_a_run_is_deleted_at_run_end() {
    let h = Home::new();
    assert!(h.launcher(&["run", "create", "one"]).status.success());
    decide(
        &h,
        "run.one.decisions",
        "worker-1",
        "owner",
        "tabs or spaces in the parser line?",
        "spaces, two",
    );
    assert!(h.launcher(&["run", "end", "one"]).status.success());
    let e = h.fail("worker-2", &["find", "run.one.decisions", "tabs or spaces"]);
    assert!(e.contains("not open"), "{e}");
}

#[test]
fn klatch_has_no_merge_command() {
    let h = Home::new();
    let help = h.ok("w", &["--help"]);
    let commands: Vec<&str> = help
        .lines()
        .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert!(commands.contains(&"post"), "{help}");
    for c in &commands {
        assert!(!c.contains("merge"), "a merge command: {c}");
    }
    let e = h.fail("w", &["merge", "r", "7"]);
    assert!(e.contains("unrecognized subcommand"), "{e}");
}

#[test]
fn a_review_queue_view_survives_the_worker_that_made_it_leaving_or_being_revoked() {
    let h = Home::new();
    let b = issue(&h, "w-1", &[]);
    for body in ["pr: #7 add the thing", "ready: #7"] {
        let o = h.worker(&b, &["post", "r", body]);
        assert!(o.status.success(), "{}", text(&o));
    }
    let o = h.worker(&b, &["ask", "r", "review: PR #7"]);
    assert!(o.status.success(), "{}", text(&o));
    // the worker says it is done, then its credential is revoked (what its SessionEnd hook does)
    assert!(h.worker(&b, &["status", "r", "done"]).status.success());
    assert!(h.launcher(&["worker", "revoke", "w-1"]).status.success());
    let board = h.ok("owner", &["board", "r"]);
    assert!(board.contains("review: PR #7"), "{board}");
    assert!(
        board.contains("#7") && board.contains("add the thing"),
        "{board}"
    );
    assert!(board.contains("1. #7 waiting"), "{board}");
}

#[test]
fn a_review_ask_by_an_expired_member_stays_open() {
    let h = Home::new();
    let b = issue(&h, "w-1", &["--ttl", "1"]);
    let o = h.worker(&b, &["ask", "r", "review: PR #7"]);
    // on a loaded runner the credential may expire before the ask; then there is nothing to check
    if !o.status.success() {
        assert!(text(&o).contains("expired"), "{}", text(&o));
        return;
    }
    std::thread::sleep(std::time::Duration::from_millis(2200));
    let asks = h.ok("owner", &["asks", "r"]);
    assert!(asks.contains("review: PR #7"), "{asks}");
}

#[test]
fn a_review_ask_is_ended_only_by_a_member_other_than_its_asker() {
    let h = Home::new();
    h.ok("w-1", &["post", "r", "pr: #7 add the thing"]);
    h.ok("w-1", &["ask", "r", "review: PR #7"]);
    // the asker's own close leaves it open, in `asks` and on the board, and says so (a note, not an error)
    let o = h.run("w-1", &["post", "r", "closed #2 ok"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("review ask"), "{}", text(&o));
    let asks = h.ok("owner", &["asks", "r"]);
    assert!(asks.contains("review: PR #7"), "{asks}");
    let board = h.ok("owner", &["board", "r"]);
    assert!(board.contains("review: PR #7"), "{board}");
    h.ok("w-1", &["post", "r", "closed #2 unresolved"]);
    assert!(h.ok("owner", &["asks", "r"]).contains("review: PR #7"));
    // another member's close ends it
    h.ok("owner", &["post", "r", "closed #2 ok"]);
    assert!(!h.ok("owner", &["asks", "r"]).contains("review: PR #7"));
}

#[test]
fn another_members_unresolved_close_also_ends_a_review_ask_and_a_decision_ask_keeps_asker_closes() {
    let h = Home::new();
    h.ok("w-1", &["ask", "r", "review: PR #7"]);
    h.ok("owner", &["post", "r", "closed #1 unresolved"]);
    assert!(!h.ok("owner", &["asks", "r"]).contains("review: PR #7"));
    h.ok("w-1", &["ask", "r", "decision: A or B?"]);
    let o = h.run("w-1", &["post", "r", "closed #3 ok"]);
    assert!(!text(&o).contains("review ask"), "{}", text(&o));
    assert!(!h.ok("owner", &["asks", "r"]).contains("decision: A or B?"));
}

#[test]
fn a_merged_word_from_a_plain_member_is_only_a_record_but_it_hides_the_pull_request() {
    let h = Home::new();
    h.ok("w-1", &["post", "r", "pr: #7 add the thing"]);
    h.ok("w-1", &["post", "r", "ready: #7"]);
    let before = h.ok("owner", &["board", "r"]);
    assert!(
        before.contains("#7 (open") && before.contains("1. #7 waiting"),
        "{before}"
    );
    h.ok("w-1", &["post", "r", "merged: #7"]);
    // nothing was merged (klatch has no merge method), the words are only records
    let log = h.ok("owner", &["read", "r", "--peek"]);
    assert!(log.contains("merged: #7"), "{log}");
    // but the pull request is gone from open PRs and from the queue, with no `merged` state shown
    let after = h.ok("owner", &["board", "r"]);
    assert!(!after.contains("#7 (open"), "{after}");
    assert!(!after.contains("1. #7"), "{after}");
}

// The backend contract (#2006): the launcher hands over only the bundle path, so what started the process does not matter.

#[test]
fn a_backend_that_is_not_claude_code_is_the_same_verified_member_when_given_only_a_bundle_path() {
    let h = Home::new();
    let b = issue(&h, "w-1", &[]);
    // a Codex-shaped environment: a thread id and no typed name, no key directory; the bundle names the member
    let fake = h.0.join("fake-home");
    std::fs::create_dir_all(&fake).unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_clear()
        .env("HOME", &fake)
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_IDENTITY_FILE", &b)
        .env("CODEX_THREAD_ID", "019e0000-0000-7000-8000-000000000001")
        .args(["post", "r", "from a codex shaped backend"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let read = h.ok("owner", &["read", "r", "--peek"]);
    assert!(
        read.contains("w-1") && !read.contains("w-1 (unverified)"),
        "{read}"
    );
    assert!(!read.contains("019e0000"), "{read}");
}

#[test]
fn a_new_launch_gets_a_new_bundle_and_a_revoked_one_stays_revoked() {
    let h = Home::new();
    let first = issue(&h, "w-1", &[]);
    assert!(h.launcher(&["worker", "revoke", "w-1"]).status.success());
    let second = issue(&h, "w-2", &[]);
    assert_ne!(
        std::fs::read_to_string(&first).unwrap(),
        std::fs::read_to_string(&second).unwrap()
    );
    let o = h.worker(&first, &["post", "r", "x"]);
    assert!(
        !o.status.success() && text(&o).contains("revoked"),
        "{}",
        text(&o)
    );
    assert!(h.worker(&second, &["post", "r", "y"]).status.success());
}

#[test]
fn a_queue_state_word_from_a_plain_member_is_ignored() {
    let h = Home::new();
    h.ok("w-1", &["post", "r", "pr: #7 add the thing"]);
    h.ok("w-1", &["post", "r", "ready: #7"]);
    h.ok("w-1", &["post", "r", "integrating: #7"]);
    h.ok("w-1", &["post", "r", "dropped: #7 not wanted"]);
    let board = h.ok("owner", &["board", "r"]);
    assert!(board.contains("1. #7 waiting"), "{board}");
    assert!(
        !board.contains("integrating") && !board.contains("dropped"),
        "{board}"
    );
}

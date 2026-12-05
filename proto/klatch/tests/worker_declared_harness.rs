//! #880: the launcher declares the harness it starts for a local worker (`klatch worker issue --harness H`); `who` and
//! the board show it labelled `declared`, never as the plain harness and never as a change to evidence. The word is a
//! fixed vocabulary, so anything else is refused before a credential is issued.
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

#[test]
fn a_declared_harness_is_shown_labelled_declared_by_who_and_the_board() {
    let h = Home::new();
    let b = issue(&h, "w-1", &["--harness", "claude-code"]);
    let plain = issue(&h, "w-2", &[]);
    assert!(h.worker(&b, &["post", "r", "hi"]).status.success());
    assert!(h.worker(&plain, &["post", "r", "hi"]).status.success());
    let who = text(&h.worker(&b, &["who", "r"]));
    let line = |name: &str| {
        who.lines()
            .find(|l| l.starts_with(name))
            .unwrap_or_else(|| panic!("{who}"))
            .to_string()
    };
    assert!(
        line("w-1").contains("harness declared by credential: claude-code"),
        "{who}"
    );
    assert!(!line("w-1").contains("\tharness:"), "{who}");
    assert!(line("w-1").contains("evidence: credentialed"), "{who}");
    assert!(!line("w-2").contains("declared"), "{who}");
    let board = text(&h.worker(&b, &["board", "r"]));
    assert!(
        board.contains("harness declared by credential: claude-code"),
        "{board}"
    );
}

#[test]
fn a_harness_outside_the_vocabulary_is_refused_and_issues_nothing() {
    let h = Home::new();
    let out = h.0.join("w-1.bundle");
    for bad in [
        "",
        "CODEX",
        "codex ",
        "claude",
        "codex\nevidence: credentialed",
        "\u{1b}[31mcodex",
        "x; rm -rf",
    ] {
        let o = h.launcher(&[
            "worker",
            "issue",
            "w-1",
            "--clearance",
            "internal",
            "--out",
            out.to_str().unwrap(),
            "--harness",
            bad,
        ]);
        assert!(!o.status.success(), "{bad:?} was accepted");
        let said = text(&o);
        assert!(
            said.contains("claude-code") && said.contains("codex"),
            "{said}"
        );
        assert!(!said.contains('\u{1b}'), "{said:?}");
    }
    assert!(!out.exists(), "a refused issue wrote a bundle");
    assert!(text(&h.launcher(&["worker", "list"])).trim().is_empty());
}

#[test]
fn a_batch_declares_the_same_harness_for_each_worker() {
    let h = Home::new();
    let dir = h.0.join("bundles");
    let o = h.launcher(&[
        "worker",
        "issue",
        "--count",
        "2",
        "--prefix",
        "batch",
        "--clearance",
        "internal",
        "--harness",
        "codex",
        "--out-dir",
        dir.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", text(&o));
    let b1 = dir.join("batch-1.bundle");
    assert!(h.worker(&b1, &["post", "r", "hi"]).status.success());
    assert!(
        h.worker(&dir.join("batch-2.bundle"), &["post", "r", "hi"])
            .status
            .success()
    );
    let who = text(&h.worker(&b1, &["who", "r"]));
    assert_eq!(
        who.matches("harness declared by credential: codex").count(),
        2,
        "{who}"
    );
}

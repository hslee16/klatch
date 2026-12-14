//! The declared harness on `who` and the board (#880).
use super::*;

#[test]
fn who_and_the_board_label_a_declared_harness_and_show_nothing_when_none() {
    let mut a = peer("alice", 990, None);
    a.declared_harness = Some("claude-code".into());
    let b = peer("bob", 990, None);
    let who = render_who(&[a, b], 1000, false);
    let line = |name: &str| {
        who.lines()
            .find(|l| l.starts_with(name))
            .unwrap()
            .to_string()
    };
    assert!(
        line("alice").contains("\tharness declared by credential: claude-code\t"),
        "{who}"
    );
    assert!(
        !line("alice").contains("\tharness:"),
        "never the plain label: {who}"
    );
    assert!(!line("bob").contains("declared"), "{who}");

    let member = |name: &str, declared: Option<&str>| BoardMember {
        status_ts: 0,
        name: name.into(),
        last_seen: 990,
        status: None,
        parent: None,
        parked: None,
        kind: None,
        place: None,
        advisory: false,
        evidence: Default::default(),
        harness_shown: None,
        declared_harness: declared.map(String::from),
        seat: None,
    };
    let board = Board {
        room: "lobby".into(),
        members: vec![member("alice", Some("codex")), member("bob", None)],
        ..Default::default()
    };
    let out = render_board(&board, 1000);
    let l = |name: &str| {
        out.lines()
            .find(|l| l.trim_start().starts_with(name))
            .unwrap()
            .to_string()
    };
    assert!(
        l("alice").contains(", harness declared by credential: codex, evidence:"),
        "{out}"
    );
    assert!(!l("alice").contains(", harness:"), "{out}");
    assert!(!l("bob").contains("declared"), "{out}");
}

#[test]
fn a_hostile_declared_harness_text_is_flattened_and_bounded_on_who_and_the_board() {
    // the gateway only supplies a word of the closed vocabulary; the display holds its own rule anyway
    let evil = format!("codex\u{1b}[31m\r\n\u{7}forged\tcolumn{}", "x".repeat(5000));
    let mut a = peer("alice", 990, None);
    a.declared_harness = Some(evil.clone());
    let who = render_who(&[a], 1000, false);
    assert_eq!(who.lines().count(), 1, "one line: {who:?}");
    assert!(!who.contains('\u{1b}') && !who.contains('\u{7}') && !who.contains('\r'));
    assert!(who.len() < 1000, "bounded: {}", who.len());

    let board = Board {
        room: "lobby".into(),
        members: vec![BoardMember {
            status_ts: 0,
            name: "alice".into(),
            last_seen: 990,
            status: None,
            parent: None,
            parked: None,
            kind: None,
            place: None,
            advisory: false,
            evidence: Default::default(),
            harness_shown: None,
            declared_harness: Some(evil),
            seat: None,
        }],
        ..Default::default()
    };
    let out = render_board(&board, 1000);
    assert!(!out.contains('\u{1b}') && !out.contains('\u{7}') && !out.contains('\r'));
    let line = out
        .lines()
        .find(|l| l.trim_start().starts_with("alice"))
        .unwrap();
    assert!(line.len() < 1000, "bounded: {}", line.len());
}

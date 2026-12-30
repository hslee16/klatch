//! The private `overlap:` note (#3062): when another member's claim is refused, or an edit is warned, on a path someone
//! holds, klatch tells the holder at their next turn, once per claimer and claim.
mod common;

use common::*;

fn world() -> (Home, String) {
    let h = Home::new();
    let p = h.0.join("proj");
    std::fs::create_dir_all(p.join(".git")).unwrap();
    std::fs::create_dir_all(p.join("src")).unwrap();
    let p = p.canonicalize().unwrap().to_str().unwrap().to_string();
    for who in ["alice", "bob", "carol"] {
        h.ok(who, &["join", "lobby"]);
    }
    (h, p)
}

/// What `who`'s next turn is told.
fn turn(h: &Home, who: &str) -> String {
    let body = format!(r#"{{"session_id":"s-{who}","hook_event_name":"UserPromptSubmit"}}"#);
    let o = hook_with_payload(
        h,
        Some(who),
        &body,
        &["hook", "--event", "UserPromptSubmit"],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn told(out: &str) -> usize {
    out.matches("overlap: ").count()
}

#[test]
fn a_refused_claim_tells_the_holder_once() {
    let (h, _) = world();
    h.ok("alice", &["claim", "lobby", "src/a.rs"]);
    h.fail("bob", &["claim", "lobby", "src/a.rs"]);
    let out = turn(&h, "alice");
    assert_eq!(told(&out), 1, "{out}");
    assert!(out.contains("bob") && out.contains("src/a.rs"), "{out}");
    assert_eq!(told(&turn(&h, "bob")), 0, "the claimer was already refused");
    h.fail("bob", &["claim", "lobby", "src/a.rs"]);
    assert_eq!(told(&turn(&h, "alice")), 0, "once per claimer and claim");
    h.fail("carol", &["claim", "lobby", "src/a.rs"]);
    let out = turn(&h, "alice");
    assert_eq!(told(&out), 1, "{out}");
    assert!(out.contains("carol"), "{out}");
}

#[test]
fn a_warned_edit_tells_the_holder_once() {
    let (h, p) = world();
    h.ok("alice", &["claim", "lobby", &format!("{p}/src/a.rs")]);
    let body = format!(
        r#"{{"session_id":"s-bob","hook_event_name":"PreToolUse","cwd":"{p}","tool_name":"Edit","tool_input":{{"file_path":"{p}/src/a.rs"}}}}"#
    );
    for _ in 0..2 {
        let o = hook_with_payload(
            &h,
            Some("bob"),
            &body,
            &["hook", "--event", "PreToolUse", "--pre-edit-warn"],
        );
        assert!(String::from_utf8_lossy(&o.stdout).contains("alice"));
    }
    let out = turn(&h, "alice");
    assert_eq!(told(&out), 1, "{out}");
    assert!(out.contains("bob"), "{out}");
    assert_eq!(told(&turn(&h, "alice")), 0);
}

#[test]
fn work_items_and_disjoint_paths_say_nothing() {
    let (h, _) = world();
    for held in ["ticket:7", "role:steward", "src/a.rs"] {
        h.ok("alice", &["claim", "lobby", held]);
    }
    h.fail("bob", &["claim", "lobby", "ticket:7"]);
    h.fail("bob", &["claim", "lobby", "role:steward"]);
    h.ok("bob", &["claim", "lobby", "src/b.rs"]);
    let out = turn(&h, "alice");
    assert_eq!(told(&out), 0, "{out}");
}

#[test]
fn a_claim_released_before_the_next_turn_says_nothing() {
    let (h, _) = world();
    h.ok("alice", &["claim", "lobby", "src/a.rs"]);
    h.fail("bob", &["claim", "lobby", "src/a.rs"]);
    h.ok("alice", &["release", "lobby", "src/a.rs"]);
    let out = turn(&h, "alice");
    assert_eq!(told(&out), 0, "{out}");
}

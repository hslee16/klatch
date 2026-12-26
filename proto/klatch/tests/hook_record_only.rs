//! `klatch hook --record-only` (#3080): notes that a hook ran, for a member's time, and nothing else: it prints nothing
//! and leaves the unread mail unread.
mod common;

use common::*;

#[test]
fn record_only_prints_nothing_leaves_mail_unread_and_counts_the_time() {
    let s = Home::new();
    s.ok("w1", &["join", "team"]);
    s.ok("w2", &["post", "team", "@w1 unread-mail-marker"]);
    for event in ["UserPromptSubmit", "PostToolUse", "Stop"] {
        let out = s.ok(
            "w1",
            &["hook", "--no-join", "--record-only", "--event", event],
        );
        assert_eq!(out, "", "{event}");
    }
    let stats = s.ok("w1", &["stats", "--me", "--json"]);
    assert!(stats.contains("\"tool_calls\":1"), "{stats}");
    let digest = s.ok("w1", &["hook", "--no-join"]);
    assert!(digest.contains("unread-mail-marker"), "{digest}");
}

//! What a requester is told about a crossing (#497): each recorded outcome has its own state and fixed reason.

use super::super::crossing::status_of;
use crate::store::QueuedReview;

fn row(verdict: &str, applied: &str) -> QueuedReview {
    QueuedReview {
        id: 1,
        room: "vault".into(),
        seq: 1,
        to_label: "public".into(),
        reason: String::new(),
        ts: 0,
        to_room: "open".into(),
        requester: "alice".into(),
        verdict: verdict.into(),
        detail: String::new(),
        redacted: String::new(),
        applied: applied.into(),
    }
}

#[test]
fn each_outcome_has_its_state_and_names_its_category() {
    for (verdict, applied, state, category) in [
        ("", "", "waiting", ""),
        ("deny", "", "denied", "should not cross"),
        ("allow", "released", "released", ""),
        ("allow", "blocked:private-term", "blocked", "(private-term)"),
        ("allow", "blocked:credential", "blocked", "(credential)"),
        ("allow", "blocked:canary", "blocked", "(canary)"),
        ("allow", "blocked:gone", "blocked", "(gone)"),
        ("redact", "blocked:empty", "blocked", "(empty)"),
        ("redact", "blocked:too-large", "blocked", "(too-large)"),
        ("allow", "blocked:sealed-text", "blocked", "(sealed-text)"),
        ("allow", "blocked:stopped", "blocked", "(stopped)"),
        ("allow", "blocked:some-new-rule", "blocked", "(floor)"),
        ("allow", "", "approved", "waiting to be released"),
    ] {
        let (got, reason) = status_of(&row(verdict, applied));
        assert_eq!(got, state, "{verdict} {applied}");
        assert!(reason.contains(category), "{verdict} {applied}: {reason}");
        assert_eq!(reason.is_empty(), category.is_empty(), "{applied}");
    }
}

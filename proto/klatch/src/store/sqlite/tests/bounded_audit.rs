//! A bounded audit row (#2442): per own marker, per class total, per window, with the left-out count stored.

use super::*;
use crate::store::{AuditBound, NewAudit, PolicyStore};

fn bound<'a>(same: &'a str) -> AuditBound<'a> {
    AuditBound {
        class: "; quiet",
        same,
        window_secs: 60,
        total: 3,
        summary_action: "hits-throttled",
        summary_noun: "hits not recorded",
    }
}

fn keep(s: &SqliteStore, (target, who): (&str, &str), now: i64) -> bool {
    let detail = format!("by {who}; quiet");
    let same = format!("by {who};");
    s.record_audit_bounded(&NewAudit::new("hit", target, &detail), &bound(&same), now)
        .unwrap()
}

fn details(s: &SqliteStore, action: &str) -> Vec<(i64, String)> {
    s.audit_log(1000)
        .unwrap()
        .into_iter()
        .filter(|a| a.action == action)
        .map(|a| (a.ts, a.detail))
        .collect()
}

#[test]
fn one_row_for_each_own_marker_and_target_and_the_rest_counted_in_the_store() {
    let s = SqliteStore::open_in_memory().unwrap();
    assert!(keep(&s, ("r1", "bob"), 100));
    assert!(!keep(&s, ("r1", "bob"), 101), "same member and target");
    assert!(keep(&s, ("r2", "bob"), 102), "another target");
    assert!(keep(&s, ("r1", "cy"), 103), "another member");
    assert!(!keep(&s, ("r3", "dee"), 104), "the class is full at 3");
    assert_eq!(details(&s, "hit").len(), 3);
    // 100..119 is minute 60..119 and the minute 120 starts after: both left-out hits are in minute 60
    assert_eq!(
        details(&s, "hits-throttled"),
        [(60, "2 hits not recorded".to_string())]
    );
}

#[test]
fn rows_of_another_class_do_not_count_and_the_window_slides() {
    let s = SqliteStore::open_in_memory().unwrap();
    for i in 0..5 {
        s.record_audit(&NewAudit::new("hit", "r1", &format!("by x{i}; loud")), 100)
            .unwrap();
    }
    assert!(keep(&s, ("r1", "bob"), 100), "loud rows are not the class");
    assert!(!keep(&s, ("r1", "bob"), 159));
    assert!(
        keep(&s, ("r1", "bob"), 161),
        "the row at 100 is out of the window"
    );
    assert_eq!(
        details(&s, "hits-throttled"),
        [(120, "1 hits not recorded".to_string())]
    );
}

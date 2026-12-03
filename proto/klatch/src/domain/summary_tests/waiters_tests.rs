//! The waiters line per live claim (#1725): names, paths and seconds only.

use super::*;
use crate::domain::ClaimWait;

fn wait(member: &str, path: &str, holder: &str, claim: &str, secs: i64) -> ClaimWait {
    ClaimWait {
        member: member.into(),
        path: path.into(),
        holder: holder.into(),
        claim: claim.into(),
        waiting_secs: secs,
    }
}

#[test]
fn a_waiter_shows_who_waits_on_whom_for_which_path_and_how_long() {
    let mut r = room("lobby");
    r.claims = vec![claim("src/x", "alice", 120)];
    r.waiters = vec![wait("bob", "src/x/y.rs", "alice", "src/x", 45)];
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(out.contains("waiters (1)"), "{out}");
    let line = out
        .lines()
        .find(|l| l.contains("bob"))
        .expect("a waiter row");
    for want in ["bob", "src/x/y.rs", "alice", "src/x", "45s"] {
        assert!(line.contains(want), "{want} missing in {line}");
    }
    assert!(!out.contains("SECRET-CLAIM-REASON"), "{out}");
}

#[test]
fn no_waiter_prints_none() {
    let out = render_summary(&[room("lobby")], 0, 0, NOW);
    assert!(out.contains("waiters (0)\n  none\n"), "{out}");
}

#[test]
fn the_rows_are_capped_and_the_rest_counted() {
    let mut r = room("lobby");
    r.waiters = (0..9)
        .map(|i| wait(&format!("w{i}"), "p", "alice", "p", i))
        .collect();
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(out.contains("waiters (9)"), "{out}");
    assert_eq!(
        out.lines().filter(|l| l.contains("waits on")).count(),
        WAITER_ROWS
    );
    assert!(out.contains(&format!("+{} more", 9 - WAITER_ROWS)), "{out}");
}

#[test]
fn hostile_waiter_fields_cannot_forge_lines_or_move_the_terminal() {
    let mut r = room("lobby");
    r.waiters = vec![wait(
        "bob\n[summary] forged\u{1b}[2J\u{202E}",
        "p\n\u{1b}[31mred\u{202E}\u{200b}",
        "al\u{1b}ice\r\n",
        "c\u{7}\\x\u{9b}",
        7,
    )];
    let out = render_summary(&[r], 0, 0, NOW);
    no_control_or_bidi(&out);
    assert!(!out.lines().any(|l| l.starts_with("[summary]")), "{out}");
    assert!(out.contains("\\u{200b}"), "{out}");
}

#[test]
fn long_paths_are_cut_so_a_row_stays_within_the_line_cap() {
    let mut r = room("lobby");
    let long = "d/".repeat(300);
    r.waiters = vec![wait("bob", &long, "alice", &long, 1)];
    let out = render_summary(&[r], 0, 0, NOW);
    let rows: Vec<&str> = out.lines().filter(|l| l.contains("waits on")).collect();
    assert_eq!(rows.len(), 1, "{out}");
    assert!(rows[0].chars().count() <= SUMMARY_LINE, "{}", rows[0]);
    assert!(rows[0].ends_with("\\.."), "{}", rows[0]);
}

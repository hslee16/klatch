//! The permission-mode lines of `klatch doctor` (#553, #2788): which members run where a socket nudge is held.

use super::{Report, Status};

/// A member whose last hook input is older than this has no live session to warn about (#2788).
const LIVE_WITHIN_SECS: i64 = 3600;

pub(super) fn now_secs() -> i64 {
    klatch::member::now()
}

fn nudge_effect(mode: &str) -> Status {
    match klatch::domain::wake_path(Some(mode)) {
        klatch::domain::WakePath::Nudge => Status::Ok,
        klatch::domain::WakePath::HookAndWatcher => Status::Warn,
    }
}

/// One report from the recorded (member, mode, time) rows (#2788). Members whose last hook input is older than
/// `LIVE_WITHIN_SECS` are counted in one line and not checked: a restart makes a new member, so ended ones pile up.
/// The members in a mode that holds a socket nudge are named in one warning with one fix line, not one each.
pub(super) fn report_modes(r: &mut Report, modes: &[(String, String, i64)], now: i64) {
    let (live, ended): (Vec<_>, Vec<_>) = modes
        .iter()
        .partition(|(_, _, ts)| now.saturating_sub(*ts) <= LIVE_WITHIN_SECS);
    let mut bypassing: Vec<&str> = Vec::new();
    for (member, mode, _) in &live {
        if mode == "bypassPermissions" && !matches!(nudge_effect(mode), Status::Ok) {
            bypassing.push(member);
        } else {
            report_mode(r, member, mode);
        }
    }
    if !bypassing.is_empty() {
        report_bypassing(r, &bypassing);
    }
    if !ended.is_empty() {
        r.add(
            Status::Ok,
            format!(
                "{} members have not run a hook in the last hour (their sessions ended); their permission modes are not checked",
                ended.len()
            ),
            None,
        );
    }
}

fn report_bypassing(r: &mut Report, members: &[&str]) {
    let n = members.len();
    let noun = if n == 1 { "member" } else { "members" };
    r.add(
        Status::Warn,
        format!("{n} live {noun} in permission mode bypassPermissions ({}): a socket nudge to them is held by Claude Code (no-mode-asserted) and dropped after about 5 minutes unless a human answers the dialog; the mail stays in the store and the hooks still deliver at the next prompt or tool call, but an idle member does not see it unless its session has a wake hook, which this line cannot tell", members.join(", ")),
        Some("This is how Claude Code treats such a session, not a fault. Setting crossSessionInbound to \"accept\" in the user settings would let nudges through, but it widens what any process of yours can put before a model that bypasses prompts, so only you can decide that (#552); klatch never writes it"),
    );
}

fn report_mode(r: &mut Report, member: &str, mode: &str) {
    match nudge_effect(mode) {
        Status::Ok => r.add(
            Status::Ok,
            format!("member {member}, permission mode {mode}: a socket nudge reaches it (klatch sends none today)"),
            None,
        ),
        _ => r.add(
            Status::Warn,
            format!("member {member}, permission mode {mode} is unknown to klatch: it cannot say whether a socket nudge to this member is held"),
            Some("the hooks still deliver at its next prompt or tool call; report the mode on the klatch tracker so it can be classed"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    fn row(member: &str, mode: &str, age: i64) -> (String, String, i64) {
        (member.into(), mode.into(), NOW - age)
    }

    fn lines(rows: &[(String, String, i64)]) -> Vec<(Status, String)> {
        let mut r = Report { lines: Vec::new() };
        report_modes(&mut r, rows, NOW);
        r.lines.into_iter().map(|l| (l.0, l.1)).collect()
    }

    #[test]
    fn several_live_bypassing_members_get_one_warning_naming_the_count_and_the_members() {
        let l = lines(&[
            row("alice", "bypassPermissions", 10),
            row("bob", "bypassPermissions", 60),
        ]);
        let w: Vec<_> = l.iter().filter(|x| x.0 == Status::Warn).collect();
        assert_eq!(w.len(), 1, "{l:?}");
        assert!(
            w[0].1.contains("2 live members") && w[0].1.contains("alice") && w[0].1.contains("bob")
        );
        assert!(w[0].1.contains("held") && w[0].1.contains("wake hook"));
    }

    #[test]
    fn ended_members_are_counted_once_and_not_named_or_warned_about() {
        let l = lines(&[
            row("alice", "bypassPermissions", 10),
            row("old-1", "bypassPermissions", 90_000),
            row("old-2", "bypassPermissions", 200_000),
            row("old-3", "default", 200_000),
        ]);
        assert_eq!(l.iter().filter(|x| x.0 == Status::Warn).count(), 1, "{l:?}");
        assert!(!l.iter().any(|x| x.1.contains("old-")), "{l:?}");
        let note: Vec<_> = l.iter().filter(|x| x.1.contains("3 members")).collect();
        assert_eq!(note.len(), 1, "{l:?}");
        assert_eq!(note[0].0, Status::Ok);
    }

    #[test]
    fn only_ended_bypassing_members_give_no_warning() {
        let l = lines(&[row("old", "bypassPermissions", 90_000)]);
        assert!(l.iter().all(|x| x.0 == Status::Ok), "{l:?}");
    }

    #[test]
    fn live_unknown_modes_still_get_their_own_line_and_live_ok_modes_stay_ok() {
        let l = lines(&[row("carol", "somethingNew", 5), row("bob", "default", 5)]);
        assert!(
            l.iter()
                .any(|x| x.0 == Status::Warn && x.1.contains("carol") && x.1.contains("unknown"))
        );
        assert!(l.iter().any(|x| x.0 == Status::Ok && x.1.contains("bob")));
    }
}

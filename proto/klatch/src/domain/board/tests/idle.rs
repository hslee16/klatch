use super::*;

#[test]
fn an_idle_member_with_a_machine_status_stays_listed_for_hours_with_its_age() {
    // 30 minutes silent, `idle (auto)` since then (#2770)
    let idle = MemberInfo {
        status_ts: 5000 - 1800,
        ..peer("landing", 5000 - 1800, Some("idle (auto)"))
    };
    let out = render_who(&[idle], 5000, false);
    assert!(
        out.contains("landing\tlast seen 1800s ago")
            && out.contains("status: idle (auto) (30m ago)"),
        "{out}"
    );
    assert!(!out.contains("not seen for over"), "{out}");
}

#[test]
fn a_working_or_parked_machine_status_is_kept_like_idle_but_not_past_the_long_window() {
    for s in ["working (auto)", "parked (auto)"] {
        let out = render_who(&[peer("a", 5000 - 3600, Some(s))], 5000, false);
        assert!(out.contains("a\tlast seen 3600s ago"), "{s}: {out}");
    }
    let old = peer("z", 5000 - MEMBER_RETENTION_SECS - 1, Some("idle (auto)"));
    let out = render_who(&[old], 5000, false);
    assert!(!out.contains("z\t"), "{out}");
    assert!(out.contains("1 other not seen for over"), "{out}");
}

#[test]
fn a_member_whose_session_ended_or_with_no_machine_status_keeps_the_ten_minute_rule() {
    let m = [
        peer("ended", 1000 - 1800, Some("done session ended")),
        peer("said", 1000 - 1800, Some("busy")),
        peer("plain", 1000 - 1800, None),
    ];
    let out = render_who(&m, 1000, false);
    assert!(
        !out.contains("ended\t") && !out.contains("said\t") && !out.contains("plain\t"),
        "{out}"
    );
    assert!(out.contains("3 others not seen for over"), "{out}");
}

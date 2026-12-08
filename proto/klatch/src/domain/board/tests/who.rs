use super::*;

#[test]
fn who_lists_recent_members_with_status_and_counts_the_long_gone() {
    let m = [
        peer("fresh", 990, Some("busy")),
        peer("old-1", 1, None),
        peer("old-2", 2, Some("done session ended")),
    ];
    let out = render_who(&m, 1000, false);
    assert!(
        out.contains("fresh\tlast seen 10s ago (liveness, not progress)\tstatus: busy"),
        "{out}"
    );
    assert!(!out.contains("old-1") && !out.contains("old-2"), "{out}");
    assert!(
        out.contains("2 others not seen for over 10 minutes (who --all lists them)"),
        "{out}"
    );
}

#[test]
fn no_age_is_printed_negative_when_the_reader_clock_is_behind() {
    let m = [peer("alice", 1500, Some("busy"))];
    let who = render_who(&m, 1000, false);
    assert!(
        who.contains("last seen 0s ago") && !who.contains("-"),
        "{who}"
    );
    let board = Board {
        room: "lobby".into(),
        asks: vec![OpenAsk {
            seq: 1,
            sender: "bob".into(),
            text: "seeking: x".into(),
            ts: 1500,
            ..Default::default()
        }],
        offers: vec![Offer {
            sender: "carol".into(),
            seq: 2,
            text: "offering: y".into(),
            ts: 1400,
        }],
        members: vec![BoardMember {
            status_ts: 0,
            name: "alice".into(),
            last_seen: 1500,
            status: Some("busy".into()),
            parent: None,
            parked: None,
            kind: None,
            place: None,
            advisory: false,
            evidence: Default::default(),
            harness_shown: None,
            declared_harness: None,
        }],
        ..Default::default()
    };
    let out = render_board(&board, 1000);
    assert!(!out.contains("-"), "a negative age was printed: {out}");
    assert!(
        out.contains("unclaimed 0s") && out.contains("(0s ago)"),
        "{out}"
    );
}

#[test]
fn a_child_session_is_shown_with_its_parent_in_who_and_on_the_board() {
    let mut child = peer("worker", 990, None);
    child.parent = Some("lead".into());
    let who = render_who(&[child, peer("lead", 990, None)], 1000, false);
    assert!(
        who.contains("worker\tlast seen 10s ago (liveness, not progress)\tchild of lead"),
        "{who}"
    );
    let line = who.lines().find(|l| l.starts_with("lead")).unwrap();
    assert!(!line.contains("child of"), "{line}");
    let board = Board {
        room: "lobby".into(),
        members: vec![BoardMember {
            status_ts: 0,
            name: "worker".into(),
            last_seen: 990,
            status: None,
            parent: Some("lead".into()),
            parked: None,
            kind: None,
            place: None,
            advisory: false,
            evidence: Default::default(),
            harness_shown: None,
            declared_harness: None,
        }],
        ..Default::default()
    };
    let text = render_board(&board, 1000);
    assert!(
        text.contains("worker last seen 10s ago, child of lead"),
        "{text}"
    );
}

#[test]
fn a_members_kind_is_shown_in_who_and_on_the_board_and_a_member_without_one_shows_none() {
    let mut bot = peer("grok", 990, None);
    bot.kind = Some(crate::domain::MemberKind::Bot);
    let who = render_who(&[bot, peer("plain", 990, None)], 1000, false);
    let grok = who.lines().find(|l| l.starts_with("grok")).unwrap();
    assert!(grok.contains("\tkind: bot"), "{grok}");
    let plain = who.lines().find(|l| l.starts_with("plain")).unwrap();
    assert!(!plain.contains("kind"), "{plain}");
    let board = Board {
        room: "lobby".into(),
        members: vec![BoardMember {
            status_ts: 0,
            name: "grok".into(),
            last_seen: 990,
            status: Some("busy".into()),
            parent: None,
            parked: None,
            kind: Some(crate::domain::MemberKind::Service),
            place: None,
            advisory: false,
            evidence: Default::default(),
            harness_shown: None,
            declared_harness: None,
        }],
        ..Default::default()
    };
    let text = render_board(&board, 1000);
    assert!(
        text.contains("grok last seen 10s ago, kind: service, status: busy"),
        "{text}"
    );
}

#[test]
fn a_kind_never_carries_text_a_member_wrote() {
    // the kind is a closed vocabulary rendered from an enum, so no member text can reach the line
    for k in [
        crate::domain::MemberKind::Session,
        crate::domain::MemberKind::Bot,
        crate::domain::MemberKind::Service,
        crate::domain::MemberKind::Human,
    ] {
        let mut m = peer("x", 999, None);
        m.kind = Some(k);
        let who = render_who(&[m], 1000, false);
        assert!(who.contains(&format!("\tkind: {}", k.word())), "{who}");
        assert_eq!(who.lines().count(), 1);
    }
}

#[test]
fn who_all_lists_everyone_and_says_nothing_about_hiding() {
    let m = [peer("fresh", 990, None), peer("old", 1, None)];
    let out = render_who(&m, 1000, true);
    assert!(
        out.contains("fresh") && out.contains("old\tlast seen 999s ago"),
        "{out}"
    );
    assert!(!out.contains("not seen for over"), "{out}");
}

#[test]
fn who_with_nobody_gone_has_no_count_line_and_one_gone_is_singular() {
    let out = render_who(&[peer("a", 999, None)], 1000, false);
    assert!(!out.contains("not seen for over"), "{out}");
    let one = render_who(&[peer("a", 999, None), peer("b", 1, None)], 1000, false);
    assert!(
        one.contains("1 other not seen for over 10 minutes"),
        "{one}"
    );
}

#[test]
fn who_text_cannot_forge_a_line() {
    let out = render_who(&[peer("x\nforged line", 999, Some("a\nb"))], 1000, true);
    assert_eq!(out.lines().count(), 1, "{out}");
}

#[test]
fn now_reads_ages_and_never_goes_negative() {
    let now = Now(100);
    assert_eq!(now.since(40), 60);
    assert_eq!(now.since(100), 0);
    assert_eq!(
        now.since(160),
        0,
        "a reader clock behind the writer is not a negative age"
    );
}

#[test]
fn who_line_shows_repo_and_dir_and_flattens_them() {
    let mut m = peer("alice", 1000, None);
    m.place = Some(MemberPlace {
        repository: Some("git:proj-1".into()),
        directory: Some("pro\nj".into()),
        scope_differs: false,
    });
    let shown = render_who(&[m], 1000, true);
    assert_eq!(shown.lines().count(), 1, "{shown:?}");
    assert!(shown.contains("repo: git:proj-1\tdir: pro j"), "{shown:?}");
}

#[test]
fn the_short_directory_name_is_the_last_component_and_nothing_more() {
    assert_eq!(short_dir_name("/a/b/proj"), Some("proj".into()));
    assert_eq!(short_dir_name("/a/b/proj/"), Some("proj".into()));
    assert_eq!(short_dir_name("proj"), Some("proj".into()));
    assert_eq!(short_dir_name("/"), None);
    assert_eq!(short_dir_name(""), None);
    assert_eq!(
        short_dir_name(&format!("/x/{}", "d".repeat(100)))
            .unwrap()
            .len(),
        40
    );
}

#[test]
fn a_status_shows_how_long_ago_it_was_set_on_who_and_the_board() {
    let who = render_who(&[aged("a", "done", 1000 - 720)], 1000, false);
    assert!(who.contains("status: done (12m ago)"), "{who}");
    let mut b = sample();
    b.members[1].status_ts = 100 - 45;
    assert!(
        render_board(&b, 100).contains("api-1 last seen 60s ago, status: done leaving (45s ago)")
    );
}

#[test]
fn a_status_of_unknown_age_shows_no_age() {
    let who = render_who(&[aged("a", "done", 0)], 1000, false);
    assert!(who.contains("status: done"), "{who}");
    assert!(!who.contains("ago)"), "{who}");
}

#[test]
fn the_age_is_in_the_largest_whole_unit() {
    assert_eq!(age_phrase(59), "59s");
    assert_eq!(age_phrase(60), "1m");
    assert_eq!(age_phrase(3 * 3600 + 59), "3h");
    assert_eq!(age_phrase(2 * 86_400 + 5), "2d");
    assert_eq!(age_phrase(-5), "0s");
}

#[test]
fn who_shows_the_mode_and_never_claims_a_wake_route() {
    let text = render_who(
        &[
            with_mode("byp", Some("bypassPermissions")),
            with_mode("zed", Some("default")),
            with_mode("new", None),
        ],
        1000,
        true,
    );
    let line = |n: &str| text.lines().find(|l| l.starts_with(n)).unwrap().to_string();
    assert!(
        line("byp").contains("\tmode: bypassPermissions (wake: not verified)"),
        "{text}"
    );
    assert!(
        line("zed").contains("\tmode: default (wake: not verified)"),
        "{text}"
    );
    assert!(
        line("new").contains("\tmode: unknown (wake: not verified)"),
        "{text}"
    );
}

#[test]
fn a_mode_with_control_characters_cannot_break_the_who_line() {
    let text = render_who(&[with_mode("x", Some("a\tb\nc"))], 1000, true);
    assert_eq!(text.lines().count(), 1, "{text:?}");
}

#[test]
fn who_marks_an_advisory_member_and_leaves_others_unmarked() {
    let mut flagged = peer("flagged", 990, None);
    flagged.advisory = true;
    let out = render_who(&[flagged, peer("plain", 990, None)], 1000, false);
    let line = |name: &str| {
        out.lines()
            .find(|l| l.starts_with(name))
            .unwrap()
            .to_string()
    };
    assert!(
        line("flagged").contains("\tadvisory: harness lacks a capability this room asked for"),
        "{out}"
    );
    assert!(!line("plain").contains("advisory"), "{out}");
}

#[test]
fn who_marks_a_declared_scope_that_differs_from_the_derived_repository() {
    // #894: the declared scope wins; the mismatch is only made visible, as one fixed word and never a path
    let mut m = peer("alice", 1000, None);
    m.place = Some(MemberPlace {
        repository: Some("git:proj-1".into()),
        directory: Some("proj".into()),
        scope_differs: true,
    });
    let shown = render_who(&[m], 1000, true);
    assert!(shown.contains("\tscope!=repo"), "{shown:?}");
    let mut same = peer("bob", 1000, None);
    same.place = Some(MemberPlace {
        repository: Some("git:proj-1".into()),
        directory: Some("proj".into()),
        scope_differs: false,
    });
    assert!(!render_who(&[same], 1000, true).contains("scope!=repo"));
}

#[test]
fn who_and_the_board_show_each_members_evidence_level() {
    use crate::domain::EvidenceLevel;
    let mut a = peer("alice", 990, None);
    a.evidence = EvidenceLevel::Credentialed;
    let mut b = peer("bob", 990, None);
    b.evidence = EvidenceLevel::Evidenced;
    let c = peer("carol", 990, None);
    let who = render_who(&[a, b, c], 1000, false);
    let line = |name: &str| {
        who.lines()
            .find(|l| l.starts_with(name))
            .unwrap()
            .to_string()
    };
    assert!(line("alice").ends_with("\tevidence: credentialed"), "{who}");
    assert!(line("bob").ends_with("\tevidence: evidenced"), "{who}");
    assert!(line("carol").ends_with("\tevidence: unverified"), "{who}");

    let member = |name: &str, evidence| BoardMember {
        status_ts: 0,
        name: name.into(),
        last_seen: 990,
        status: None,
        parent: None,
        parked: None,
        kind: None,
        place: None,
        advisory: false,
        evidence,
        harness_shown: None,
        declared_harness: None,
    };
    let board = Board {
        room: "lobby".into(),
        members: vec![
            member("alice", EvidenceLevel::Credentialed),
            member("bob", EvidenceLevel::Evidenced),
            member("carol", EvidenceLevel::Unverified),
        ],
        ..Default::default()
    };
    let out = render_board(&board, 1000);
    for (name, word) in [
        ("alice", "credentialed"),
        ("bob", "evidenced"),
        ("carol", "unverified"),
    ] {
        let l = out
            .lines()
            .find(|l| l.trim_start().starts_with(name))
            .unwrap();
        assert!(l.ends_with(&format!(", evidence: {word}")), "{out}");
    }
}

#[test]
fn who_and_the_board_show_the_harness_when_known_and_nothing_when_not() {
    let mut a = peer("alice", 990, None);
    a.harness_shown = Some("claude-code".into());
    let b = peer("bob", 990, None);
    let who = render_who(&[a, b], 1000, false);
    let line = |name: &str| {
        who.lines()
            .find(|l| l.starts_with(name))
            .unwrap()
            .to_string()
    };
    assert!(line("alice").contains("\tharness: claude-code\t"), "{who}");
    assert!(
        !line("bob").contains("harness"),
        "blank when unknown: {who}"
    );

    let member = |name: &str, harness: Option<&str>| BoardMember {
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
        harness_shown: harness.map(String::from),
        declared_harness: None,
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
    assert!(l("alice").contains(", harness: codex, evidence:"), "{out}");
    assert!(!l("bob").contains("harness"), "{out}");
}

#[test]
fn a_hostile_harness_text_is_flattened_and_bounded_on_who_and_the_board() {
    // the gateway only ever supplies a fixed word; this holds the display to its own rule if that ever changes
    let evil = format!("codex\u{1b}[31m\r\n\u{7}forged\tcolumn{}", "x".repeat(5000));
    let mut a = peer("alice", 990, None);
    a.harness_shown = Some(evil.clone());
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
            harness_shown: Some(evil),
            declared_harness: None,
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

/// #2352: status, park phrase, place and harness are member text, shown by the body rule (#1803).
#[test]
fn who_escapes_hidden_characters_in_status_park_place_and_harness() {
    let mut m = peer("a", 999, Some("s\u{202e}t\u{e0041}"));
    m.parked = Some(crate::domain::Parked {
        why: "p\u{200b}k".into(),
        back_by: 2000,
    });
    m.place = Some(crate::domain::MemberPlace {
        repository: Some("re\u{2066}po".into()),
        directory: Some("d\u{feff}ir".into()),
        scope_differs: false,
    });
    m.harness_shown = Some("h\u{202e}s".into());
    m.declared_harness = Some("d\u{202e}h".into());
    let out = render_who(&[m], 1000, true);
    for hidden in ['\u{202e}', '\u{e0041}', '\u{200b}', '\u{2066}', '\u{feff}'] {
        assert!(!out.contains(hidden), "{out:?}");
    }
    for shown in [
        "status: s\\u{202e}t\\u{e0041}",
        "p\\u{200b}k",
        "repo: re\\u{2066}po",
        "dir: d\\u{feff}ir",
        "harness: h\\u{202e}s",
        "harness declared by credential: d\\u{202e}h",
    ] {
        assert!(out.contains(shown), "{shown}: {out:?}");
    }
}

#[test]
fn who_keeps_emoji_arabic_and_japanese_and_never_splits_an_escape_in_a_long_harness() {
    let status =
        "\u{1f468}\u{200d}\u{1f469} \u{645}\u{6cc}\u{200c}\u{62e} \u{65e5}\u{3000}\u{672c}";
    let mut m = peer("a", 999, Some(status));
    m.harness_shown = Some(format!("{}\u{202e}tail", "h".repeat(20)));
    let out = render_who(&[m], 1000, true);
    assert!(out.contains(&format!("status: {status}")), "{out:?}");
    assert!(
        out.contains(&format!("harness: {}\t", "h".repeat(20))),
        "{out:?}"
    );
}

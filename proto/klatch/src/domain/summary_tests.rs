use super::*;
use crate::domain::{BoardMember, OpenAsk};

const NOW: i64 = 1_000_000;

fn member(name: &str, seen_ago: i64, status: Option<&str>) -> BoardMember {
    BoardMember {
        name: name.into(),
        last_seen: NOW - seen_ago,
        status: status.map(String::from),
        status_ts: NOW - seen_ago,
        parent: None,
        parked: None,
        kind: None,
        place: None,
        advisory: false,
    }
}

fn ask(seq: i64, sender: &str, age: i64, claimed: bool) -> OpenAsk {
    OpenAsk {
        seq,
        sender: sender.into(),
        text: "SECRET-ASK-TEXT".into(),
        ts: NOW - age,
        claimed,
        ..Default::default()
    }
}

fn claim(path: &str, owner: &str, left: i64) -> Claim {
    Claim {
        path: path.into(),
        owner: owner.into(),
        reason: "SECRET-CLAIM-REASON".into(),
        expires: NOW + left,
        scope: String::new(),
    }
}

fn room(name: &str) -> SummaryRoom {
    SummaryRoom {
        room: name.into(),
        board: Board {
            room: name.into(),
            ..Default::default()
        },
        claims: vec![],
        stuck: vec![],
    }
}

fn no_control_or_bidi(out: &str) {
    for c in out.chars() {
        let bidi = matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200F}' | '\u{061C}' | '\u{FEFF}' | '\u{2028}' | '\u{2029}');
        assert!(
            !bidi && (c == '\n' || !c.is_control()),
            "unsafe char {c:?} in {out}"
        );
    }
}

#[test]
fn shows_members_status_asks_claims_and_stuck_without_any_text_body() {
    let mut r = room("lobby");
    r.board.members = vec![member("alice", 90, Some("working: ticket 5"))];
    r.board.asks = vec![ask(12, "bob", 300, false)];
    r.claims = vec![claim("src/x", "alice", 120)];
    r.stuck = vec![StuckEvent::StaleAsk {
        ask: 12,
        asker: "bob".into(),
        age_secs: 300,
    }];
    let out = render_summary(&[r], 0, 0, NOW);
    for want in [
        "[lobby]",
        "alice",
        "seen 90s ago",
        "working: ticket 5",
        "#12 bob unclaimed 300s",
        "src/x",
        "120s left",
        "stale_ask ask #12",
    ] {
        assert!(out.contains(want), "missing {want:?} in {out}");
    }
    assert!(!out.contains("SECRET"), "a body or reason leaked: {out}");
}

#[test]
fn hostile_names_paths_and_status_text_cannot_inject_lines_or_controls() {
    let mut r = room("lobby");
    r.board.members = vec![member(
        "evil\u{1b}[31m\n[summary] forged",
        5,
        Some("ok\n[board x]\u{202E}gnp.exe\u{1b}]0;title\u{7}\u{200B}"),
    )];
    r.board.asks = vec![ask(1, "a\nb\u{202E}", 5, true)];
    r.claims = vec![claim("p\nath\u{1b}[2J\u{2066}", "o\u{0}wner", 50)];
    r.stuck = vec![StuckEvent::ClaimDeadlock {
        members: vec!["x\ny".into()],
    }];
    let out = render_summary(&[r], 0, 0, NOW);
    no_control_or_bidi(&out);
    for line in out.lines() {
        assert!(
            !line.starts_with("[summary] forged") && !line.starts_with("[board"),
            "forged line: {line}"
        );
    }
    // names keep the plain alphabet; anything else becomes `?`
    assert!(out.contains("evil?[31m??[summary]?forged") || out.contains("evil?"));
    assert!(!out.contains("evil\u{1b}"));
}

#[test]
fn hidden_characters_in_a_path_are_escaped_so_two_paths_do_not_look_alike() {
    let mut r = room("lobby");
    r.claims = vec![
        claim("src/a\u{202e}txt.exe", "bob", 50),
        claim("src/atxt.exe", "bob", 50),
    ];
    let out = render_summary(&[r], 0, 0, NOW);
    no_control_or_bidi(&out);
    assert!(out.contains("src/a\\u{202e}txt.exe"), "{out}");
    assert!(out.contains("src/atxt.exe"), "{out}");
}

#[test]
fn every_line_is_clipped_and_long_status_text_is_cut() {
    let mut r = room("lobby");
    r.board.members = vec![member("alice", 1, Some(&"x".repeat(5000)))];
    r.claims = vec![claim(&"p".repeat(5000), "alice", 5)];
    let out = render_summary(&[r], 0, 0, NOW);
    // a command is never clipped (a cut command would run something else), so the footer is exempt
    let listed = out.split("to intervene").next().unwrap();
    assert!(
        listed.lines().all(|l| l.chars().count() <= SUMMARY_LINE),
        "{out}"
    );
}

#[test]
fn a_huge_world_is_bounded_in_rows_rooms_lines_bytes_and_time() {
    let started = std::time::Instant::now();
    let rooms: Vec<SummaryRoom> = (0..40)
        .map(|n| {
            let mut r = room(&format!("room-{n}"));
            r.board.members = (0..500)
                .map(|i| member(&format!("m{n}-{i}"), i, Some("busy")))
                .collect();
            r.board.stale_members = 300;
            r.board.asks = (0..3000).map(|i| ask(i, "a", i, false)).collect();
            r.claims = (0..2000)
                .map(|i| claim(&format!("f{i}"), "alice", 100))
                .collect();
            r.stuck = (0..1000)
                .map(|i| StuckEvent::StaleAsk {
                    ask: i,
                    asker: "a".into(),
                    age_secs: 1,
                })
                .collect();
            r
        })
        .collect();
    let out = render_summary(&rooms, 0, 7, NOW);
    assert!(started.elapsed().as_secs() < 5, "too slow");
    assert!(out.len() <= SUMMARY_MAX_BYTES + 2048, "{} bytes", out.len());
    assert!(
        out.lines().count() <= SUMMARY_MAX_LINES + 20,
        "{} lines",
        out.lines().count()
    );
    assert!(out.contains("more rooms"), "{out}");
    assert!(out.contains("more"), "{out}");
    // the intervention footer survives the cut
    assert!(out.contains("to intervene"), "{out}");
}

#[test]
fn rows_past_the_cap_are_counted_not_listed() {
    let mut r = room("lobby");
    r.board.asks = (1..=30).map(|i| ask(i, "a", i, false)).collect();
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(out.contains("+26 more"), "{out}");
    assert!(out.contains("#30 a") && !out.contains("#1 a"), "{out}");
}

#[test]
fn an_expired_claim_is_not_listed_as_live() {
    let mut r = room("lobby");
    r.claims = vec![claim("old/file", "alice", -5), claim("new/file", "bob", 5)];
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(
        out.contains("new/file") && !out.contains("old/file"),
        "{out}"
    );
    assert!(out.contains("1 lapsed"), "{out}");
}

#[test]
fn rooms_not_shown_are_a_bare_count_with_no_names() {
    let out = render_summary(&[room("lobby")], 0, 3, NOW);
    assert!(out.contains("3 other rooms not shown"), "{out}");
}

#[test]
fn an_ask_from_an_unsafe_name_gets_no_command() {
    let mut r = room("lobby");
    r.board.asks = vec![ask(4, "x;touch pwned", 50, false)];
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(!out.contains("klatch answer"), "{out}");
}

#[test]
fn members_are_listed_most_recently_seen_first() {
    let mut r = room("lobby");
    r.board.members = (0..10)
        .map(|i| member(&format!("m{i}"), 100 - i * 10, None))
        .collect();
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(out.contains("m9 ") && !out.contains("m0 "), "{out}");
}

/// The command lines of the footer: every line that starts with `    klatch `.
fn commands(out: &str) -> Vec<String> {
    out.lines()
        .filter(|l| l.starts_with("    klatch "))
        .map(|l| l.trim().to_string())
        .collect()
}

fn full_room(name: &str) -> SummaryRoom {
    let mut r = room(name);
    r.board.members = (0..9).map(|i| member(&format!("m{i}"), i, None)).collect();
    r.board.asks = (0..9).map(|i| ask(i + 1, "a", i, false)).collect();
    r.claims = (0..9)
        .map(|i| claim(&format!("f{i}"), "alice", 100))
        .collect();
    r.stuck = (0..9)
        .map(|i| StuckEvent::StaleAsk {
            ask: i,
            asker: "a".into(),
            age_secs: 1,
        })
        .collect();
    r
}

#[test]
fn every_printed_command_is_a_whole_runnable_line_with_its_explanation_above() {
    let mut r = room("lobby");
    r.claims = vec![claim("src/x", "holder-1", 100)];
    r.board.asks = vec![ask(9, "bob", 700, false)];
    let out = render_summary(&[r], 0, 0, NOW);
    let cmds = commands(&out);
    assert_eq!(
        cmds,
        [
            "klatch admin remove --room=lobby -- holder-1",
            "klatch answer -- lobby 9 \"closed by the human\"",
            "klatch mute -- lobby",
            "klatch admin pause",
        ]
    );
    let lines: Vec<&str> = out.lines().collect();
    for (i, l) in lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("    klatch "))
    {
        assert!(
            !l.contains('(') && !l.contains('#'),
            "not a bare command: {l}"
        );
        assert!(lines[i - 1].starts_with("  - "), "no explanation above {l}");
    }
}

#[test]
fn names_that_start_with_a_dash_stay_after_a_double_dash() {
    let mut r = room("--all-rooms");
    r.claims = vec![claim("p", "-rf", 100)];
    r.board.asks = vec![ask(2, "-h", 50, false)];
    let out = render_summary(&[r], 0, 0, NOW);
    let cmds = commands(&out);
    assert!(
        cmds.contains(&"klatch admin remove --room=--all-rooms -- -rf".to_string()),
        "{cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| c.starts_with("klatch answer -- --all-rooms 2 ")),
        "{cmds:?}"
    );
    assert!(
        cmds.contains(&"klatch mute -- --all-rooms".to_string()),
        "{cmds:?}"
    );
}

#[test]
fn a_lapsed_claim_gets_no_admin_remove() {
    let mut r = room("lobby");
    r.claims = vec![claim("gone", "ghost", -5)];
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(!out.contains("admin remove"), "{out}");
}

#[test]
fn a_room_name_outside_the_plain_alphabet_gets_no_command_of_any_kind() {
    let mut r = room("bad room;x");
    r.claims = vec![claim("p", "holder", 100)];
    r.board.asks = vec![ask(2, "bob", 50, false)];
    let out = render_summary(&[r], 0, 0, NOW);
    let cmds = commands(&out);
    assert_eq!(cmds, ["klatch admin pause"], "{out}");
}

#[test]
fn counts_are_exact_and_grammatical() {
    let one = render_summary(&[room("lobby")], 1, 1, NOW);
    assert!(
        one.contains("+1 more room (") && one.contains("\n1 other room not shown"),
        "{one}"
    );
    let many = render_summary(&[room("lobby")], 4, 2, NOW);
    assert!(
        many.contains("+4 more rooms (") && many.contains("2 other rooms not shown"),
        "{many}"
    );
    let none = render_summary(&[room("lobby")], 0, 0, NOW);
    assert!(
        !none.contains("more room") && !none.contains("not shown"),
        "{none}"
    );
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("room-{i}")).collect()
}

#[test]
fn eight_readable_rooms_list_four_and_count_four_more_after_four_reads() {
    let reads = std::cell::Cell::new(0);
    let g = gather(names(8), |n| {
        reads.set(reads.get() + 1);
        Ok::<_, ()>(room(n))
    });
    assert_eq!((g.rooms.len(), g.more, g.not_shown), (SUMMARY_ROOMS, 4, 0));
    assert_eq!(
        reads.get(),
        SUMMARY_ROOMS,
        "more rooms were read than are listed"
    );
}

#[test]
fn five_thousand_rooms_cost_a_bounded_number_of_reads_and_count_exactly() {
    let reads = std::cell::Cell::new(0);
    let g = gather(names(5000), |n| {
        reads.set(reads.get() + 1);
        Ok::<_, ()>(room(n))
    });
    assert_eq!(
        (g.rooms.len(), g.more, g.not_shown),
        (SUMMARY_ROOMS, 4996, 0)
    );
    assert_eq!(reads.get(), SUMMARY_ROOMS);
    // refused rooms are bounded too, and every room is counted once
    let reads = std::cell::Cell::new(0);
    let g = gather(names(5000), |_| {
        reads.set(reads.get() + 1);
        Err::<SummaryRoom, _>(())
    });
    assert!(reads.get() <= SUMMARY_READS, "{} reads", reads.get());
    assert_eq!(g.rooms.len() + g.more + g.not_shown, 5000);
    assert_eq!(g.not_shown, reads.get());
}

#[test]
fn dm_and_ask_rooms_are_never_read_and_are_counted_not_shown() {
    let reads = std::cell::RefCell::new(Vec::new());
    let g = gather(vec!["lobby".into(), "ask-3".into(), "dm.a.b".into()], |n| {
        reads.borrow_mut().push(n.to_string());
        Ok::<_, ()>(room(n))
    });
    assert_eq!(*reads.borrow(), ["lobby"]);
    assert_eq!((g.rooms.len(), g.more, g.not_shown), (1, 0, 2));
}

#[test]
fn a_clipped_status_is_exactly_the_cap_with_the_cut_mark() {
    let mut r = room("lobby");
    r.board.members = vec![member("alice", 1, Some(&"x".repeat(500)))];
    let out = render_summary(&[r], 0, 0, NOW);
    let want = format!("status: {}\\..", "x".repeat(STATUS_CHARS - 3));
    assert!(
        out.contains(&want) && !out.contains(&format!("{}x", "x".repeat(STATUS_CHARS - 3))),
        "{out}"
    );
    // text exactly at the cap is not marked as cut
    let mut r = room("lobby");
    r.board.members = vec![member("alice", 1, Some(&"y".repeat(STATUS_CHARS)))];
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(
        out.contains(&"y".repeat(STATUS_CHARS)) && !out.contains("yy\\.."),
        "{out}"
    );
}

#[test]
fn four_full_rooms_are_cut_at_the_line_cap_and_the_cut_is_counted() {
    let rooms: Vec<SummaryRoom> = (0..4).map(|i| full_room(&format!("r{i}"))).collect();
    let out = render_summary(&rooms, 0, 0, NOW);
    let listed = out
        .split("  +")
        .filter(|p| p.contains("more lines not shown"))
        .count();
    assert_eq!(listed, 1, "{out}");
    let shown = out
        .lines()
        .take_while(|l| !l.contains("more lines not shown"))
        .count();
    assert_eq!(shown, SUMMARY_MAX_LINES, "{out}");
    let per_room = 1
        + (1 + MEMBER_ROWS + 1)
        + (1 + ASK_ROWS + 1)
        + (1 + CLAIM_ROWS + 1)
        + (1 + STUCK_ROWS + 1);
    let dropped = 4 * per_room - SUMMARY_MAX_LINES;
    assert!(
        out.contains(&format!("+{dropped} more lines not shown")),
        "{out}"
    );
}

#[test]
fn cap_listing_stops_at_either_limit_and_counts_what_it_left() {
    let body = "aaaa\nbbbb\ncccc\ndddd\n";
    assert_eq!(cap_listing(body, 2, 1000), ("aaaa\nbbbb\n".to_string(), 2));
    assert_eq!(cap_listing(body, 1000, 10), ("aaaa\nbbbb\n".to_string(), 2));
    assert_eq!(cap_listing(body, 1000, 14), ("aaaa\nbbbb\n".to_string(), 2));
    assert_eq!(cap_listing(body, 1000, 20), (body.to_string(), 0));
    assert_eq!(cap_listing(body, 4, 1000), (body.to_string(), 0));
}

/// #1798 (B): ZWNJ, ZWJ, VS16 and the no-break spaces are allowed in a claim path but escaped in the summary.
#[test]
fn an_allowed_invisible_character_in_a_claim_path_is_escaped_in_the_summary() {
    use crate::domain::claim_chars_corpus::{all_allowed, assert_allowed_escaped};
    let mut r = room("lobby");
    r.claims = vec![claim(&all_allowed(), "bob", 50)];
    assert_allowed_escaped(&render_summary(&[r], 0, 0, NOW));
}

/// Mutant m25 of #1798: a claim path has its own column, cut to 48 characters (escapes kept whole) before the row cap.
#[test]
fn a_long_claim_path_is_cut_to_its_column_and_an_escape_is_kept_whole() {
    let mut r = room("lobby");
    let long = format!("{}\u{200c}{}", "p".repeat(36), "q".repeat(30));
    r.claims = vec![claim(&long, "bob", 50)];
    let out = render_summary(&[r], 0, 0, NOW);
    // 36 letters and the 8 character escape leave room for one more before the 3 character mark (48 in all)
    let want = format!("{}\\u{{200c}}q\\..  bob", "p".repeat(36));
    assert!(out.contains(&want), "{out}");
    assert!(!out.contains("qqq"), "{out}");
}

/// Review of 91d2333c: a real ZWNJ path and the ASCII text of its escape look different in the summary.
#[test]
fn a_real_zwnj_path_and_its_typed_escape_look_different_in_the_summary() {
    use crate::domain::claim_chars_corpus::{LITERAL_ESCAPE, REAL_ZWNJ, assert_told_apart};
    let shown = |path: &str| {
        let mut r = room("lobby");
        r.claims = vec![claim(path, "bob", 50)];
        render_summary(&[r], 0, 0, NOW)
    };
    assert_told_apart(&shown(REAL_ZWNJ), &shown(LITERAL_ESCAPE));
}

/// The row cap keeps the escapes its fields wrote as they are (not `\u{5c}u{..}` again) and still escapes what a field
/// let through raw: a hidden character, a control character, a bare backslash, a backslash that starts no escape.
#[test]
fn the_row_cap_keeps_field_escapes_and_escapes_anything_raw() {
    assert_eq!(row_pieces("a\\u{200c}b").concat(), "a\\u{200c}b");
    assert_eq!(row_pieces("a\\u{5c}u{41}").concat(), "a\\u{5c}u{41}");
    assert_eq!(row_pieces("\u{200c}\u{1b}x").concat(), "\\u{200c} x");
    for raw in ["\\", "\\u", "\\u{", "\\u{}", "\\u{zz}", "\\u{1234567}"] {
        assert!(row_pieces(raw).concat().starts_with("\\u{5c}"), "{raw}");
    }
    assert_eq!(row_pieces("x\\u{200c}y").len(), 3);
}

/// #1924 (2): the row cap passes the whole cut mark `\..` through raw, so it can pass a typed one through as well if a field
/// is ever let into a row raw. The carve-out is exactly that three-byte mark (a shorter prefix is escaped), it slices at a
/// character boundary whatever follows it, and no field a row is built from holds a raw one today.
#[test]
fn the_cut_mark_carve_out_is_exactly_the_mark_and_slices_at_a_character_boundary() {
    assert_eq!(row_pieces("a\\..\u{e9}").concat(), "a\\..\u{e9}");
    assert_eq!(row_pieces("a\\..\u{1f600}").len(), 3);
    // a backslash with one dot, or with another character, is a bare backslash and is escaped
    for raw in ["\\.x", "\\.\u{e9}", "\\.", "\\x.."] {
        assert!(row_pieces(raw).concat().starts_with("\\u{5c}"), "{raw}");
    }
}

/// #1924 (2): a typed `\..` (and one followed by a multi-byte character) in every free-text field a summary row is built
/// from comes out escaped, never as the bare cut mark: if a raw field is ever added to a row this fails, and a typed mark
/// would pass for a cut. The asker of a stuck ask is left out on purpose: it is a member name, and a name cannot hold a
/// backslash, so that line is the one place a field reaches the row cap raw (found by this test, #1924).
#[test]
fn a_typed_cut_mark_in_any_free_text_row_field_never_comes_out_as_the_bare_mark() {
    let hostile = "\\..\u{e9}";
    let mut r = room(hostile);
    r.board.members = vec![member(hostile, 90, Some(hostile))];
    r.board.asks = vec![ask(12, hostile, 300, true)];
    r.claims = vec![claim(hostile, hostile, 120)];
    r.stuck = vec![StuckEvent::StaleAsk {
        ask: 12,
        asker: "bob".into(),
        age_secs: 300,
    }];
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(out.contains("\\u{5c}.."), "{out}");
    assert!(!out.contains("\\.."), "a bare cut mark: {out}");
}

/// #1876 (1): a path cut at the column and an uncut one that ends in `..` must not render the same. The cut mark starts
/// with a bare backslash, which no escaped field holds.
#[test]
fn a_cut_claim_path_is_told_apart_from_an_uncut_one_ending_in_dots() {
    let shown = |path: &str| {
        let mut r = room("lobby");
        r.claims = vec![claim(path, "bob", 50)];
        render_summary(&[r], 0, 0, NOW)
    };
    let stem = format!("/w/{}", "a".repeat(37));
    // 40 + 8 characters: the uncut path ends in `..`; the cut one is longer
    let uncut = shown(&format!("{stem}\\.."));
    let cut = shown(&format!("{stem}\\\\"));
    assert_ne!(uncut, cut);
    assert!(
        uncut.contains(&format!("{stem}\\u{{5c}}..  bob")),
        "{uncut}"
    );
    assert!(cut.contains(&format!("{stem}\\..  bob")), "{cut}");
    // a plain path ending in dots, at the column, is shown as it is
    let plain = format!("/w/{}..", "b".repeat(40));
    assert!(shown(&plain).contains(&format!("{plain}  bob")), "{plain}");
    let cut = shown(&format!("/w/{}..", "b".repeat(46)));
    assert!(
        cut.contains(&format!("/w/{}\\..  bob", "b".repeat(42))),
        "{cut}"
    );
}

/// The row cap marks its own cut the same way, and the mark a field wrote stays whole through the cap.
#[test]
fn the_row_cap_mark_is_the_bare_backslash_cut_and_a_fields_mark_survives_it() {
    assert_eq!(row_pieces("a\\..").concat(), "a\\..");
    assert_eq!(row_pieces("a\\..").len(), 2);
    assert_eq!(
        row("a".repeat(SUMMARY_LINE)),
        format!("  {}\\..\n", "a".repeat(SUMMARY_LINE - 5))
    );
}

/// #1876 (2), mutant M5: a row cut by character would split an escape at the 98 column cap. A member row of a 40
/// character name and a 60 character status of escapes reaches the cap inside the status.
#[test]
fn the_row_cap_never_splits_an_escape_in_a_status_row() {
    let mut r = room("lobby");
    let name = "n".repeat(40);
    // each ZWNJ is the 8 character escape `\u{200c}`; the status column holds 7 of them (56) and a cut mark
    r.board.members = vec![member(&name, 1, Some(&"\u{200c}".repeat(30)))];
    let out = render_summary(&[r], 0, 0, NOW);
    for line in out.lines().filter(|l| l.contains("status:")) {
        let body = line.strip_suffix("\\..").unwrap_or(line);
        assert_eq!(
            body.matches("\\u{").count(),
            body.matches("\\u{200c}").count(),
            "{line}"
        );
        assert!(line.chars().count() <= SUMMARY_LINE, "{line}");
    }
    assert!(out.contains("status: \\u{200c}"), "{out}");
}

/// Old-vs-new differential for #1876: the old `cut` (a `..` mark, two characters reserved) is kept here. For text that
/// fits, the new `cut` is identical; for text that does not, the new one keeps one character fewer and its mark is
/// `\..` where the old one's was `..`.
#[test]
fn cut_differs_from_the_old_one_only_in_its_mark_and_one_character_of_room() {
    fn old(pieces: Vec<String>, max: usize) -> String {
        let width = |p: &String| p.chars().count();
        if pieces.iter().map(width).sum::<usize>() <= max {
            return pieces.concat();
        }
        let (mut out, mut len) = (String::new(), 0);
        for p in &pieces {
            if len + width(p) > max.saturating_sub(2) {
                break;
            }
            out.push_str(p);
            len += width(p);
        }
        out.push_str("..");
        out
    }
    let atoms = ["a", ".", "\\u{5c}", "\\u{200c}", "é", "z"];
    let mut seed = 11u64;
    for _ in 0..4000 {
        let mut pieces = Vec::new();
        for _ in 0..(seed % 20) {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            pieces.push(atoms[(seed >> 33) as usize % atoms.len()].to_string());
        }
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let max = 3 + (seed >> 33) as usize % 40;
        let total: usize = pieces.iter().map(|p| p.chars().count()).sum();
        let new = cut(pieces.clone(), max);
        if total <= max {
            assert_eq!(new, old(pieces, max), "{max}");
        } else {
            // the old text under a max one smaller keeps the same pieces; only the mark differs
            let want = old(pieces, max - 1);
            assert_eq!(
                new,
                format!("{}\\..", want.strip_suffix("..").unwrap()),
                "{max}"
            );
        }
    }
}

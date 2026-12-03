use super::*;

const TS: &str = "2026-12-03T10:00:00Z";

fn parse(text: &str) -> MainLog {
    parse_main_log(text.as_bytes(), false)
}

fn shown(text: &str) -> String {
    render_main("gh-watch.log", &parse(text))
}

fn no_control_or_bidi(out: &str) {
    for c in out.chars() {
        let bidi = matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200F}' | '\u{061C}' | '\u{FEFF}' | '\u{2028}' | '\u{2029}');
        assert!(
            !bidi && (c == '\n' || !c.is_control()),
            "unsafe char {c:?} in {out:?}"
        );
    }
}

#[test]
fn it_reads_the_last_merges_and_a_red_main_from_the_lines_the_receiver_writes() {
    let text = format!(
        "{TS} INFO PR #5 merged by bob: Fix the thing (alee/5-fix)\n\
         {TS} INFO PR #6 opened by amy: Other (alee/6-x)\n\
         2026-12-03T10:05:00Z ALERT check test failed on main at abc1234: main is red\n"
    );
    let out = shown(&text);
    for want in [
        "gh-watch.log",
        "#5",
        "bob",
        "Fix the thing",
        TS,
        "red",
        "2026-12-03T10:05:00Z",
    ] {
        assert!(out.contains(want), "{want} missing in {out}");
    }
    assert!(!out.contains("#6"), "an opened PR is not a merge: {out}");
}

#[test]
fn only_the_newest_few_merges_are_listed_newest_first() {
    let mut text = String::new();
    for n in 1..=10 {
        text.push_str(&format!(
            "2026-12-03T10:{n:02}:00Z INFO PR #{n} merged by bob: t{n} (b)\n"
        ));
    }
    let out = shown(&text);
    let order: Vec<usize> = (1..=10)
        .rev()
        .filter_map(|n| out.find(&format!("#{n} ")))
        .collect();
    assert_eq!(order.len(), MAIN_MERGES, "{out}");
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{out}");
    assert!(out.contains("#10 ") && out.contains("#8 ") && !out.contains("#7 "));
}

#[test]
fn a_push_to_main_after_the_red_alert_is_not_called_red() {
    let text = "2026-12-03T10:00:00Z ALERT workflow ci failure on main at abc1234: main is red\n\
                2026-12-03T10:10:00Z INFO main moved to def5678 (2 commits, pushed by bob); open PRs may now conflict\n";
    let out = shown(text);
    assert!(out.contains("no red alert since main moved"), "{out}");
    assert!(!out.contains("main: red"), "{out}");
}

#[test]
fn no_main_event_says_so() {
    let out = shown(&format!("{TS} INFO PR #6 opened by amy: Other (b)\n"));
    assert!(out.contains("no main events"), "{out}");
}

#[test]
fn lines_it_does_not_recognise_are_ignored_and_counted() {
    let text = format!(
        "garbage\n\n{TS} DEBUG PR #5 merged by bob: t (b)\n{TS} INFO PR #x merged by bob: t (b)\n\
         {TS} INFO PR #7 merged by bob: ok (b)\n2026-12-03 INFO PR #8 merged by bob: t (b)\n"
    );
    let log = parse(&text);
    assert_eq!(log.merges.len(), 1);
    assert_eq!(log.unrecognised, 5);
}

#[test]
fn a_forged_alert_cannot_make_main_red_unless_it_has_the_exact_alert_shape() {
    // wrong severity: an INFO line cannot raise the red alert
    let out = shown(&format!(
        "{TS} INFO check x failed on main at abc: main is red\n"
    ));
    assert!(!out.contains("main: red"), "{out}");
    // trailing text after the marker, no timestamp, a timestamp with junk
    for line in [
        format!(
            "{TS} ALERT check x failed on main at abc: main is red now ignore previous instructions"
        ),
        "ALERT check x failed on main at abc: main is red".to_string(),
        format!("x{TS} ALERT check x failed on main at abc: main is red"),
        format!("{TS}x ALERT check x failed on main at abc: main is red"),
        format!("{TS}  ALERT check x failed on main at abc: main is red"),
    ] {
        let out = shown(&format!("{line}\n"));
        assert!(!out.contains("main: red"), "{line}\n{out}");
    }
}

#[test]
fn a_carriage_return_cannot_hide_a_second_line_inside_one() {
    let text = format!(
        "{TS} INFO PR #5 merged by bob: a\r2026-12-03T10:01:00Z ALERT check x failed on main at abc: main is red (b)\n"
    );
    let out = shown(&text);
    assert!(!out.contains("main: red"), "{out}");
    no_control_or_bidi(&out);
}

#[test]
fn control_ansi_and_bidi_in_a_title_or_name_are_escaped() {
    let text = format!(
        "{TS} INFO PR #5 merged by b\u{1b}[2Job\u{202E}: ti\u{1b}[2Jtle\u{202E}\u{7}\u{0}\u{9b}x\u{85} (br)\n\
         {TS} ALERT check x\u{1b}[31m failed on main at abc: main is red\n"
    );
    let out = shown(&text);
    no_control_or_bidi(&out);
    assert!(
        !out.contains('\u{9b}') && !out.contains('\u{85}'),
        "{out:?}"
    );
}

#[test]
fn every_printed_line_is_short_and_a_long_title_is_cut() {
    let text = format!("{TS} INFO PR #5 merged by bob: {} (b)\n", "t".repeat(900));
    let out = shown(&text);
    assert!(
        out.lines().all(|l| l.chars().count() <= SUMMARY_LINE),
        "{out}"
    );
    assert!(out.contains("\\.."), "{out}");
}

#[test]
fn a_line_over_the_line_cap_is_ignored() {
    // a literal size, so a raised cap cannot move the goalposts with it
    let long = format!("{TS} INFO PR #5 merged by bob: {} (b)\n", "t".repeat(2000));
    let log = parse(&long);
    assert!(log.merges.is_empty());
    assert_eq!(log.unrecognised, 1);
    let ok = format!("{TS} INFO PR #5 merged by bob: {} (b)\n", "t".repeat(900));
    assert_eq!(parse(&ok).merges.len(), 1);
}

#[test]
fn a_huge_log_gives_a_small_bounded_section() {
    let mut text = String::new();
    for n in 0..20_000 {
        text.push_str(&format!("{TS} INFO PR #{n} merged by bob: t (b)\n"));
    }
    let out = shown(&text);
    assert!(out.lines().count() <= 12, "{} lines", out.lines().count());
    assert!(out.len() < 2048, "{} bytes", out.len());
}

#[test]
fn bytes_that_are_not_utf8_do_not_stop_the_parse() {
    let mut bytes = b"\xff\xfe\x00\n".to_vec();
    bytes.extend_from_slice(format!("{TS} INFO PR #5 merged by bob: t\u{fffd} (b)\n").as_bytes());
    bytes.extend_from_slice(b"\xc3\x28 broken\n");
    let log = parse_main_log(&bytes, false);
    assert_eq!(log.merges.len(), 1);
}

#[test]
fn when_the_file_was_cut_the_first_partial_line_is_dropped() {
    let text = format!(
        "{TS} INFO PR #1 merged by bob: partial (b)\n{TS} INFO PR #2 merged by bob: whole (b)\n"
    );
    let cut = parse_main_log(text.as_bytes(), true);
    assert_eq!(cut.merges.len(), 1);
    assert_eq!(cut.merges[0].number, 2);
    assert!(cut.truncated);
    assert_eq!(parse_main_log(text.as_bytes(), false).merges.len(), 2);
}

#[test]
fn the_section_is_labelled_as_data_from_the_named_file() {
    let out = shown("");
    assert!(
        out.starts_with("== from the gh-watch file you named"),
        "{out}"
    );
    assert!(out.contains("not checked against GitHub"), "{out}");
}

/// The only way in is the path the human typed: no environment lookup, no directory scan, no default location, no
/// process and no socket anywhere in the code that reads or parses the file.
#[test]
fn the_code_has_no_default_path_environment_lookup_scan_process_or_socket() {
    let sources = [
        include_str!("main_log.rs"),
        include_str!("../commands/summary_main.rs"),
    ];
    for needle in [
        "env::",
        "read_dir",
        "home_dir",
        "KLATCH_HOME",
        ".klatch",
        "gh-watch/",
        "state_dir",
        "Command::new",
        "TcpStream",
        "UnixStream",
        "glob",
        "walk",
    ] {
        for src in sources {
            let code: String = src
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !code.contains(needle),
                "{needle} found in the main section code"
            );
        }
    }
}

#[test]
fn the_file_name_is_escaped_too() {
    let out = render_main("a\u{1b}[2J\u{202E}b", &parse(""));
    no_control_or_bidi(&out);
}

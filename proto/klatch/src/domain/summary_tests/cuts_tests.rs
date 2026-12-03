//! The caps and cut marks of summary fields, rows and listings.

use super::*;

fn full_room(name: &str) -> SummaryRoom {
    let mut r = room(name);
    r.board.members = (0..9).map(|i| member(&format!("m{i}"), i, None)).collect();
    r.board.asks = (0..9).map(|i| ask(i + 1, "a", i, false)).collect();
    r.claims = (0..9)
        .map(|i| claim(&format!("f{i}"), "alice", 100))
        .collect();
    r.waiters = (0..9)
        .map(|i| crate::domain::ClaimWait {
            member: format!("w{i}"),
            path: "p".into(),
            holder: "alice".into(),
            claim: "p".into(),
            waiting_secs: i,
        })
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
        + (1 + WAITER_ROWS + 1)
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

/// The old `cut` of #1876: a `..` mark with two characters reserved.
fn old_cut(pieces: &[String], max: usize) -> String {
    let width = |p: &String| p.chars().count();
    if pieces.iter().map(width).sum::<usize>() <= max {
        return pieces.concat();
    }
    let (mut out, mut len) = (String::new(), 0);
    for p in pieces {
        if len + width(p) > max.saturating_sub(2) {
            break;
        }
        out.push_str(p);
        len += width(p);
    }
    out.push_str("..");
    out
}

/// The next value of a small linear congruential generator.
fn next_seed(seed: u64) -> u64 {
    seed.wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407)
}

/// Pieces drawn from the atoms of a row (plain letters, dots, escapes, a multi-byte letter), and the seed after them.
fn random_pieces(mut seed: u64) -> (Vec<String>, u64) {
    let atoms = ["a", ".", "\\u{5c}", "\\u{200c}", "é", "z"];
    let mut pieces = Vec::new();
    for _ in 0..(seed % 20) {
        seed = next_seed(seed);
        pieces.push(atoms[(seed >> 33) as usize % atoms.len()].to_string());
    }
    (pieces, seed)
}

/// Old-vs-new differential for #1876: the old `cut` (a `..` mark, two characters reserved) is kept here. For text that
/// fits, the new `cut` is identical; for text that does not, the new one keeps one character fewer and its mark is
/// `\..` where the old one's was `..`.
#[test]
fn cut_differs_from_the_old_one_only_in_its_mark_and_one_character_of_room() {
    let mut seed = 11u64;
    for _ in 0..4000 {
        let (pieces, next) = random_pieces(seed);
        seed = next_seed(next);
        let max = 3 + (seed >> 33) as usize % 40;
        let total: usize = pieces.iter().map(|p| p.chars().count()).sum();
        let new = cut(pieces.clone(), max);
        if total <= max {
            assert_eq!(new, old_cut(&pieces, max), "{max}");
            continue;
        }
        // the old text under a max one smaller keeps the same pieces; only the mark differs
        let want = old_cut(&pieces, max - 1);
        assert_eq!(
            new,
            format!("{}\\..", want.strip_suffix("..").unwrap()),
            "{max}"
        );
    }
}

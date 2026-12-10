use super::*;

/// The ranges of `hidden_format`, written out again from the Unicode names, so an edit to the table that moves an
/// endpoint is caught. A change to what is refused changes both lists (#1798).
const SPEC: &[(u32, u32)] = &[
    (0xa0, 0xa0),
    (0xad, 0xad),
    (0x34f, 0x34f),
    (0x600, 0x605),
    (0x61c, 0x61c),
    (0x6dd, 0x6dd),
    (0x70f, 0x70f),
    (0x890, 0x891),
    (0x8e2, 0x8e2),
    (0x115f, 0x1160),
    (0x1680, 0x1680),
    (0x17b4, 0x17b5),
    (0x180b, 0x180f),
    (0x2000, 0x200f),
    (0x2028, 0x202f),
    (0x205f, 0x206f),
    (0x2800, 0x2800),
    (0x3000, 0x3000),
    (0x3164, 0x3164),
    (0xfe00, 0xfe0f),
    (0xfeff, 0xfeff),
    (0xffa0, 0xffa0),
    (0xfff0, 0xfffb),
    (0x110bd, 0x110bd),
    (0x110cd, 0x110cd),
    (0x13430, 0x1343f),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    (0xe0000, 0xe0fff),
];

fn hidden(cp: u32) -> bool {
    char::from_u32(cp).is_some_and(hidden_format)
}

#[test]
fn every_range_endpoint_is_in_and_the_code_points_just_outside_are_out() {
    for &(lo, hi) in HIDDEN_RANGES {
        assert!(hidden(lo) && hidden(hi), "{lo:x}..{hi:x}");
        let others = |cp: u32| HIDDEN_RANGES.iter().any(|&(l, h)| l <= cp && cp <= h);
        assert!(hidden(lo - 1) == others(lo - 1), "below {lo:x}");
        assert!(hidden(hi + 1) == others(hi + 1), "above {hi:x}");
        assert!(lo - 1 != 0 || !hidden(0));
    }
    // sorted and not overlapping, so the table reads as one list
    for w in HIDDEN_RANGES.windows(2) {
        assert!(w[0].1 < w[1].0, "{w:x?}");
    }
}

#[test]
fn the_table_is_exactly_the_spec_over_every_code_point() {
    for cp in 0..=0x10ffffu32 {
        let want = SPEC.iter().any(|&(l, h)| l <= cp && cp <= h);
        assert_eq!(hidden(cp), want, "U+{cp:04X}");
    }
    for (cp, name) in [(0xfff0, "unassigned default ignorable"), (0xfff8, "same")] {
        assert!(hidden(cp), "{name}");
    }
    for letter in ['a', 'Z', '7', '\u{e9}', '\u{6587}', '\u{43f}', '\u{1f600}'] {
        assert!(!hidden_format(letter), "{letter:?}");
    }
}

/// The code points owner decision B allows in a claim (#1798), written out again: ZWNJ, ZWJ, VS16, U+00A0, U+202F.
const CLAIM_ALLOWED_SPEC: [u32; 5] = [0x200c, 0x200d, 0xfe0f, 0xa0, 0x202f];

#[test]
fn a_claim_refuses_exactly_controls_and_the_table_without_the_allowed_four_over_every_code_point() {
    for cp in 0..=0x10ffffu32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let in_spec = SPEC.iter().any(|&(l, h)| l <= cp && cp <= h);
        // #1872: U+3000 and the ideographic variation selectors are allowed too (Japanese names)
        let allowed =
            CLAIM_ALLOWED_SPEC.contains(&cp) || cp == 0x3000 || (0xe0100..=0xe01ef).contains(&cp);
        let want = c.is_control() || (in_spec && !allowed);
        assert_eq!(claim_refused(c), want, "U+{cp:04X}");
    }
    // the allowed ones are still escaped on every display
    for cp in CLAIM_ALLOWED_SPEC {
        let c = char::from_u32(cp).unwrap();
        assert!(unshowable(c), "U+{cp:04X}");
        assert_eq!(safe_line(&c.to_string()), format!("\\u{{{cp:x}}}"));
    }
    // VS15 stays refused: it is not typed into names the way VS16 is
    assert!(claim_refused('\u{fe0e}'));
}

/// Review of 91d2333c: a real ZWNJ and the ASCII text of its escape must not look alike, so a literal backslash is an
/// escape too (as in `shown`), kept whole by a cut.
#[test]
fn a_literal_backslash_is_escaped_so_an_escape_cannot_be_typed() {
    use crate::domain::claim_chars_corpus::{LITERAL_ESCAPE, REAL_ZWNJ, assert_told_apart};
    assert_told_apart(&safe_line(REAL_ZWNJ), &safe_line(LITERAL_ESCAPE));
    assert_eq!(safe_pieces("a\\"), ["a", "\\u{5c}"]);
    // a cut keeps the backslash escape whole or drops it
    for (text, n, want) in [
        ("C:\\x", 99, "C:\\u{5c}x"),
        ("ab\\cd", 8, "ab\\u{5c}\\..."),
        ("ab\\cd", 7, "ab\\..."),
    ] {
        assert_eq!(safe_clip(text, n), want, "{text} {n}");
    }
}

#[test]
fn safe_clip_never_splits_an_escape_and_marks_a_cut() {
    let s = "ab\u{202e}cd";
    assert_eq!(safe_clip(s, 20), "ab\\u{202e}cd");
    // the escape is 8 characters: a cut inside it drops the whole escape
    for n in 0..12 {
        let out = safe_clip(s, n);
        assert!(out.chars().count() <= n + 4, "{n}: {out}");
        let body = out.strip_suffix("\\...").unwrap_or(&out);
        let opens = body.matches("\\u{").count();
        let whole = body.matches("\\u{202e}").count();
        assert_eq!(opens, whole, "{n}: {out}");
    }
    assert_eq!(safe_clip(s, 3), "ab\\...");
    assert_eq!(safe_clip("abc", 3), "abc");
    assert_eq!(safe_clip("abcd", 3), "abc\\...");
}

/// #1798: a stored claim path may hold bidi or invisible characters; a line shows them as escapes and keeps letters.
#[test]
fn safe_line_escapes_hidden_characters_and_keeps_letters() {
    assert_eq!(
        super::safe_line("src/\u{202e}txt.exe"),
        "src/\\u{202e}txt.exe"
    );
    assert_eq!(
        super::safe_line("a\u{2800}b\u{3164}\u{e0041}"),
        "a\\u{2800}b\\u{3164}\\u{e0041}"
    );
    assert_eq!(super::safe_line("a\nb\u{1b}"), "a b ");
    assert_eq!(
        super::safe_line("caf\u{e9} \u{6587}\u{66f8}"),
        "caf\u{e9} \u{6587}\u{66f8}"
    );
}

#[test]
fn shown_leaves_a_plain_name_alone_and_escapes_the_rest() {
    for plain in [
        "",
        "alice",
        "a-b_c.d",
        "bad name",
        "x:y/z*",
        &"n".repeat(128),
    ] {
        assert_eq!(super::shown(plain), plain);
    }
    assert_eq!(super::shown("a\u{1b}[31m"), "a\\u{1b}[31m");
    assert_eq!(super::shown("a\u{202e}b\u{e0041}"), "a\\u{202e}b\\u{e0041}");
    assert_eq!(super::shown("a\nb\r\t\0"), "a\\u{a}b\\u{d}\\u{9}\\u{0}");
    assert_eq!(super::shown("\u{e9}\u{ff41}"), "\\u{e9}\\u{ff41}");
    assert_eq!(super::shown("a\\b"), "a\\u{5c}b");
}

#[test]
fn shown_leaves_the_double_quote_alone_and_a_quoted_value_stays_bounded_ascii() {
    // documented: a quote passes through, so a quoted site cannot tell where a value with a quote ends
    assert_eq!(super::shown("a\"b"), "a\"b");
    let quoted = format!(
        "\"{}\", and I only look",
        super::shown(format!("x\", \u{1b}[2J{}", "n".repeat(500)))
    );
    assert!(quoted.is_ascii() && !quoted.chars().any(char::is_control));
    assert!(quoted.len() < 200, "{}", quoted.len());
}

#[test]
fn shown_is_capped_pure_ascii_whatever_the_input() {
    let hostile = format!("\u{1b}[31m\u{202e}\u{e0041}\r\n{}", "n".repeat(100 * 1024));
    let t = super::shown(&hostile);
    assert!(t.is_ascii() && !t.chars().any(char::is_control));
    assert_eq!(t.len(), super::MAX_AUDIT_TARGET);
    assert!(t.ends_with(super::TRUNCATED));
    // exactly at the cap is not cut; one over is
    assert_eq!(super::shown("a".repeat(128)).len(), 128);
    assert!(super::shown("a".repeat(129)).ends_with(super::TRUNCATED));
    // a cut never splits an escape, even when the cap falls inside one
    for pad in 0..40 {
        let t = super::shown(format!("{}{}", "a".repeat(pad + 90), "\u{202e}".repeat(20)));
        assert!(t.len() <= super::MAX_AUDIT_TARGET, "{t}");
        assert!(
            !t.trim_end_matches(super::TRUNCATED).ends_with("\\u{20"),
            "{t}"
        );
    }
}

/// The old character-based form of `valid_name` and `valid_kind`, kept as the reference the byte form must match
/// (the Kani proofs of #657 are over the byte form).
fn valid_name_by_chars(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

#[test]
fn the_byte_form_of_valid_name_and_kind_matches_the_character_form_on_every_short_string() {
    let pieces = [
        "a", "Z", "0", "-", "_", ".", " ", "/", ":", "*", "\n", "\u{e9}", "\u{ff41}",
    ];
    for s in short_strings(&pieces) {
        assert_eq!(valid_name(&s), valid_name_by_chars(&s), "{s:?}");
        assert_eq!(valid_kind(&s), valid_name_by_chars(&s), "{s:?}");
    }
    for n in 0..=45 {
        let s = "a".repeat(n);
        assert_eq!(valid_name(&s), valid_name_by_chars(&s), "{n}");
    }
    // a multi-byte character near the limit: 20 two-byte characters are 40 bytes but not in the alphabet
    assert!(!valid_name(&"\u{e9}".repeat(20)));
}

#[test]
fn names_accept_the_safe_alphabet_only() {
    assert!(valid_name("alice-1_x.y"));
    assert!(!valid_name(""));
    assert!(!valid_name("a b"));
    assert!(!valid_name("a\nb"));
    assert!(!valid_name("a/b"));
    assert!(!valid_name(&"x".repeat(41)));
    assert!(valid_name(&"x".repeat(40)));
}

#[test]
fn a_handoff_kind_is_a_short_safe_name() {
    for ok in ["plan", "work-order.v2", "a", "Review_1", &"k".repeat(40)] {
        assert!(valid_kind(ok), "{ok:?}");
    }
    for bad in [
        "",
        "has space",
        "a/b",
        "new\nline",
        "x:y",
        &"k".repeat(41),
        "é",
    ] {
        assert!(!valid_kind(bad), "{bad:?}");
    }
}

#[test]
fn a_mention_is_the_exact_name_after_an_at_sign() {
    let yes = [
        "@alice please look",
        "hi @alice.",
        "hi @alice, ok?",
        "(@alice)",
        "first line\n@alice second",
        "@bob and @alice",
    ];
    for body in yes {
        assert!(mentions(body, "alice"), "{body:?}");
    }
}

#[test]
fn a_name_inside_another_word_or_name_is_not_a_mention() {
    let no = [
        "@alice2 x",
        "@alice-1 x",
        "@alice.smith x",
        "me@alice",
        "@Alice",
        "alice",
        "@ alice",
        "",
    ];
    for body in no {
        assert!(!mentions(body, "alice"), "{body:?}");
    }
}

/// The rule before #2361, kept as the reference the new one is compared with.
fn mentions_before_2361(body: &str, member: &str) -> bool {
    let target = format!("@{member}");
    body.match_indices(&target).any(|(i, _)| {
        let before = body[..i].chars().next_back();
        let rest = &body[i + target.len()..];
        let nc = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        let after_ok = match rest.chars().next() {
            None => true,
            Some('.') => rest[1..].chars().next().is_none_or(|n| !nc(n)),
            Some(c) => !nc(c),
        };
        before.is_none_or(|c| !nc(c)) && after_ok
    })
}

#[test]
fn a_name_before_an_ellipsis_is_a_mention() {
    let yes = [
        "@bob... can you look at this?",
        "ping @bob..",
        "@bob...",
        "@bob... later",
        "@bob.. ok",
        "hi @bob....",
        "(@bob...)",
        "@bob...,",
    ];
    for body in yes {
        assert!(mentions(body, "bob"), "{body:?}");
    }
}

#[test]
fn dots_that_run_into_a_name_character_are_still_not_a_mention() {
    let no = [
        "@bob..x",
        "@bob...x",
        "@bob.smith",
        "@bob..-",
        "@bob.._",
        "@bob..9",
        "a@bob...",
        "x.@bob... ",
    ];
    for body in no {
        // `x.@bob... ` has a dot before the at sign: a name character, so not a mention.
        assert!(!mentions(body, "bob"), "{body:?}");
    }
}

#[test]
fn single_dot_and_address_cases_are_unchanged() {
    for body in ["@bob.", "@bob,", "hi @bob. Next", "@bob"] {
        assert!(mentions(body, "bob"), "{body:?}");
    }
    for body in [
        "@bob.smith",
        "a@b.c",
        "me@bob.com",
        "mail a@bob.example now",
        "@bob.1",
    ] {
        assert!(!mentions(body, "bob"), "{body:?}");
    }
    assert!(!mentions("a@b.c", "b"));
}

#[test]
fn the_new_rule_agrees_with_the_old_one_except_for_ellipsis() {
    let pieces = [
        "@bob", "@bobby", "@", " ", ".", "..", "...", ",", "-", "_", "x", "9", "a", "\n", "é",
        "bob", "!",
    ];
    // every body of up to four pieces
    let mut bodies: Vec<String> = vec![String::new()];
    let mut frontier = bodies.clone();
    for _ in 0..4 {
        let mut next = Vec::new();
        for b in &frontier {
            for p in pieces {
                next.push(format!("{b}{p}"));
            }
        }
        bodies.extend(next.iter().cloned());
        frontier = next;
    }
    let mut differing = 0;
    for body in &bodies {
        let (old, new) = (mentions_before_2361(body, "bob"), mentions(body, "bob"));
        if old != new {
            differing += 1;
            // Only a gain, and only where a run of two or more dots follows an `@bob` and then ends the name.
            assert!(!old && new, "{body:?} lost a mention");
            assert!(
                body.contains("@bob.."),
                "{body:?} changed without an ellipsis"
            );
        }
    }
    assert!(differing > 0, "the table never reached an ellipsis case");
}

#[test]
fn flat_removes_line_breaks() {
    assert_eq!(flat("a\r\nb\nc"), "a  b c");
}

#[test]
fn norm_strips_trailing_slashes() {
    assert_eq!(norm("src/"), "src");
    assert_eq!(norm("src//"), "src");
    assert_eq!(norm("/"), "/");
    assert_eq!(norm(""), "/");
}

#[test]
fn overlap_is_by_path_component() {
    assert!(overlaps("src", "src/a.rs"));
    assert!(overlaps("src/a.rs", "src"));
    assert!(overlaps("src/", "src"));
    assert!(overlaps("/", "/abs/here"));
    assert!(!overlaps("/", "relative/here")); // root covers absolute paths only
    assert!(!overlaps("src", "srcs/a.rs"));
    assert!(!overlaps("src/a", "src/b"));
}

fn overlaps_reference(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    let pre = |x: &str, y: &str| x == y || y.starts_with(&format!("{}/", x.trim_end_matches('/')));
    pre(&a, &b) || pre(&b, &a)
}

#[test]
fn overlaps_equals_its_reference_on_every_short_input() {
    // every string of up to 5 characters from / a b (the first form of `overlaps`, before the Kani rewrite, #404)
    let mut all = vec![String::new()];
    let mut layer = vec![String::new()];
    for _ in 0..5 {
        layer = layer
            .iter()
            .flat_map(|s| ['/', 'a', 'b'].map(move |c| format!("{s}{c}")))
            .collect();
        all.extend(layer.iter().cloned());
    }
    for a in &all {
        for b in &all {
            assert_eq!(overlaps(a, b), overlaps_reference(a, b), "{a:?} {b:?}");
        }
    }
}

#[test]
fn flat_leaves_no_line_separator_or_control_character() {
    for bad in [
        "\r", "\n", "\u{2028}", "\u{2029}", "\u{85}", "\u{1b}", "\t", "\u{7}",
    ] {
        let out = flat(&format!("a{bad}b"));
        assert_eq!(out, "a b", "{bad:?}");
    }
    let out = flat("x\u{1b}[2K\ry\u{2028}z\r\nw");
    assert!(
        out.chars()
            .all(|c| !c.is_control() && c != '\u{2028}' && c != '\u{2029}')
    );
    assert_eq!(
        flat("plain text, unicode: \u{e9}\u{4e2d}"),
        "plain text, unicode: \u{e9}\u{4e2d}"
    );
}

/// #1876 (1): the cut marker starts with a bare backslash, which an escaped body never holds (every backslash is the
/// escape `\u{5c}`), so a cut text and an uncut one that ends in dots are never the same string.
#[test]
fn a_cut_is_never_identical_to_an_uncut_text_that_ends_in_dots() {
    let body = "a".repeat(37);
    let uncut = safe_clip(&format!("{body}\\..."), 160);
    let cut = safe_clip(&format!("{body}\\{}", "z".repeat(200)), 44);
    assert_eq!(uncut, format!("{body}\\u{{5c}}..."));
    assert_eq!(cut, format!("{body}\\u{{5c}}z\\..."));
    assert_ne!(uncut, cut);
    let a = safe_clip(&format!("{body}..."), 40);
    let b = safe_clip(&format!("{body}.{}", "z".repeat(50)), 40);
    assert_eq!(
        (a.as_str(), b.as_str()),
        (
            format!("{body}...").as_str(),
            format!("{body}.zz\\...").as_str()
        )
    );
    assert_ne!(a, b);
    // a marker is the one place a bare backslash appears
    assert_eq!(CLIP_MARK, "\\...");
}

/// Old-vs-new differential for #1876: the old `safe_clip` (marker `...`) is kept here; the new one returns the same
/// text for every input that was not cut, and for a cut one the same text with only the marker changed.
#[test]
fn safe_clip_differs_from_the_old_one_only_in_its_cut_marker() {
    fn old(s: &str, n: usize) -> String {
        let (mut out, mut len) = (String::new(), 0);
        for piece in safe_pieces(s) {
            let w = piece.chars().count();
            if len + w > n {
                out.push_str("...");
                return out;
            }
            out.push_str(&piece);
            len += w;
        }
        out
    }
    let atoms = [
        "a",
        ".",
        "\\",
        "\u{200c}",
        "\u{202e}",
        "é",
        "\n",
        "z",
        "\u{1f600}",
    ];
    let mut seed = 7u64;
    for _ in 0..4000 {
        let mut s = String::new();
        for _ in 0..(seed % 24) {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            s.push_str(atoms[(seed >> 33) as usize % atoms.len()]);
        }
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let n = (seed >> 33) as usize % 40;
        let (o, w) = (old(&s, n), safe_clip(&s, n));
        if safe_line(&s).chars().count() > n {
            let body = o.strip_suffix("...").expect("a cut text ends in the mark");
            // the literal mark, not the constant: a CLIP_MARK of `...` must fail here (#1924)
            assert_eq!(w, format!("{body}\\..."), "{s:?} {n}");
        } else {
            assert_eq!(w, o, "{s:?} {n}");
        }
    }
}

/// #1872 item 1: the invisible characters a claim path may hold do not tell two paths apart. Stored keys keep them;
/// the comparison does not see them.
#[test]
fn overlap_ignores_the_invisible_characters_a_claim_may_hold() {
    for c in [
        '\u{200c}',
        '\u{200d}',
        '\u{fe0f}',
        '\u{a0}',
        '\u{202f}',
        '\u{e0100}',
        '\u{e01ef}',
    ] {
        let lookalike = format!("src/a.rs{c}");
        assert!(claim_overlaps(&lookalike, "src/a.rs"), "{c:?}");
        assert!(claim_overlaps("src/a.rs", &lookalike), "{c:?}");
        assert!(claim_overlaps(&format!("sr{c}c"), "src/a.rs"), "{c:?}");
        assert!(claim_overlaps("src", &format!("src/a{c}.rs")), "{c:?}");
        assert!(!claim_overlaps(&format!("src/a{c}"), "src/ab"), "{c:?}");
    }
    // U+3000 is a space, not an invisible mark: it tells names apart
    assert!(!claim_overlaps("a\u{3000}b", "ab"));
    assert!(claim_overlaps("a\u{3000}b", "a\u{3000}b"));
}

#[test]
fn an_ascii_path_is_its_own_claim_key_without_a_copy() {
    for p in ["", "/", "src/a.rs", "a b/", "ticket:1"] {
        assert!(
            matches!(claim_key(p), std::borrow::Cow::Borrowed(q) if q == p),
            "{p:?}"
        );
    }
    // on ASCII `claim_overlaps` is `overlaps`, the function the Kani proofs cover
    let pieces = ["/", "a", "b", " "];
    for a in short_strings(&pieces) {
        for b in short_strings(&pieces) {
            assert_eq!(claim_overlaps(&a, &b), overlaps(&a, &b), "{a:?} {b:?}");
        }
    }
    // a path with a non-ASCII letter but no invisible character is not copied either
    assert!(matches!(
        claim_key("caf\u{e9}"),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn the_invisible_characters_are_stripped_for_comparison_only() {
    assert_eq!(claim_key("src/a\u{200c}.rs\u{a0}"), "src/a.rs");
    assert_eq!(claim_key("src/a.rs"), "src/a.rs");
    assert_eq!(claim_key("a\u{3000}b"), "a\u{3000}b");
}

#[test]
fn an_invisible_character_in_a_reserved_scope_name_is_found() {
    for p in [
        "merge:main\u{200c}",
        "merge\u{200d}:main",
        "ticket:602\u{200c}",
        "tick\u{fe0f}et:602",
        "pr:7\u{202f}",
        "ask:\u{a0}5",
        "ask\u{200c}:5",
        "Design-Item:66\u{200d}",
        "\u{200c}merge:main",
    ] {
        assert!(reserved_with_invisible(p), "{p:?}");
    }
    for p in [
        "src/a\u{200c}.rs",
        "ticket:602",
        "merge:main",
        "src/ticket:1\u{200c}",
        "notes/\u{645}\u{6cc}\u{200c}\u{62e}.md",
        "ticketing:1\u{200c}",
    ] {
        assert!(!reserved_with_invisible(p), "{p:?}");
    }
}

#[test]
fn a_leading_or_trailing_space_of_any_kind_is_found() {
    for p in [
        "src/a.rs ",
        " src/a.rs",
        "src/a.rs   ",
        "src/a.rs\u{a0}",
        "\u{202f}src/a.rs",
        "src/a.rs\u{3000}",
        "src/a.rs\t",
    ] {
        assert!(edge_space(p), "{p:?}");
    }
    for p in [
        "src/a b.rs",
        "src/a\u{3000}b.rs",
        "src/a.rs",
        "a",
        "src/a.rs/",
    ] {
        assert!(!edge_space(p), "{p:?}");
    }
}

#[test]
fn shown_full_keeps_printable_non_ascii_and_never_cuts() {
    let long = "d".repeat(300);
    assert_eq!(super::shown_full(&long), long);
    let jp = "/work/\u{65e5}\u{672c}\u{8a9e}/caf\u{e9}";
    assert_eq!(super::shown_full(jp), jp);
    assert_eq!(super::shown_full("a b"), "a b");
}

#[test]
fn shown_full_escapes_control_hidden_and_backslash_characters() {
    assert_eq!(super::shown_full("a\u{1b}[31m"), "a\\u{1b}[31m");
    assert_eq!(
        super::shown_full("a\u{202e}b\u{200b}c"),
        "a\\u{202e}b\\u{200b}c"
    );
    assert_eq!(super::shown_full("a\tb\nc\r"), "a\\u{9}b\\u{a}c\\u{d}");
    assert_eq!(super::shown_full("a\\b"), "a\\u{5c}b");
    assert_eq!(super::shown_full("a\u{2028}b\u{85}"), "a\\u{2028}b\\u{85}");
}

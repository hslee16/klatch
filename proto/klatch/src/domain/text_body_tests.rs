use super::*;

/// What a body may still hold unescaped (#1803): the five claim characters, and the spaces other than the plain one.
fn body_keeps(c: char) -> bool {
    CLAIM_ALLOWED_HIDDEN.contains(&c)
        || matches!(c as u32, 0x1680 | 0x2000..=0x200a | 0x205f | 0x3000)
}

#[test]
fn body_flat_escapes_every_hidden_character_but_the_kept_ones_over_every_code_point() {
    for cp in 0..=0x10ffffu32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            continue;
        }
        let got = body_flat(&format!("a{c}b"));
        if (hidden_format(c) && !body_keeps(c)) || confusable_slash(c) {
            assert_eq!(got, format!("a\\u{{{cp:x}}}b"), "{cp:x}");
        } else {
            assert_eq!(got, format!("a{c}b"), "{cp:x}");
        }
    }
}

#[test]
fn body_flat_keeps_emoji_arabic_japanese_and_a_backslash_and_folds_lines() {
    for ok in [
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} family",
        "\u{2764}\u{fe0f} heart",
        "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}",
        "\u{645}\u{631}\u{62d}\u{628}\u{627} \u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645}",
        "\u{65e5}\u{672c}\u{8a9e}\u{3000}\u{30c6}\u{30b9}\u{30c8}",
        "C:\\Users\\a and \\u{202e} typed",
    ] {
        assert_eq!(body_flat(ok), ok);
    }
    assert_eq!(body_flat("a\nb\tc\u{2028}d"), "a b c d");
}

#[test]
fn the_hook_clip_uses_the_same_body_rule() {
    use crate::domain::hook::clip;
    assert_eq!(clip("ask a\u{202e}b\nc"), "ask a\\u{202e}b c");
    assert_eq!(clip("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
}

#[test]
fn body_flat_shows_a_right_to_left_override_as_an_escape() {
    assert_eq!(body_flat("msg a\u{202e}b"), "msg a\\u{202e}b");
    assert_eq!(
        body_flat("x\u{2066}y\u{200b}z\u{feff}"),
        "x\\u{2066}y\\u{200b}z\\u{feff}"
    );
}

/// Frozen copies of `safe_pieces` and `body_flat` as they were before the health refactor (#1441): the differential
/// oracle for the two escapers, which every display of member text goes through.
mod frozen {
    use super::super::*;

    pub fn safe_pieces(s: &str) -> Vec<String> {
        let mut marks = 0;
        flat(s)
            .chars()
            .map(|c| {
                if hidden_format(c) || c == '\\' || confusable_escape(c, &mut marks) {
                    format!("\\u{{{:x}}}", c as u32)
                } else {
                    c.to_string()
                }
            })
            .collect()
    }

    pub fn body_flat(s: &str) -> String {
        let mut marks = 0;
        flat(s)
            .chars()
            .map(|c| {
                if (hidden_format(c) && !body_keeps(c)) || confusable_escape(c, &mut marks) {
                    format!("\\u{{{:x}}}", c as u32)
                } else {
                    c.to_string()
                }
            })
            .collect()
    }
}

/// A seeded xorshift64* string source over the characters the escapers care about, plus runs of combining marks.
fn seeded_strings(count: usize) -> Vec<String> {
    let pool: Vec<char> = [
        "a",
        "Z",
        "7",
        " ",
        "\\",
        "/",
        "\n",
        "\t",
        "\u{1b}",
        "\u{85}",
        "\u{2028}",
        "\u{2029}",
        "\u{a0}",
        "\u{ad}",
        "\u{200b}",
        "\u{200c}",
        "\u{200d}",
        "\u{202e}",
        "\u{2066}",
        "\u{feff}",
        "\u{fe0f}",
        "\u{fe0e}",
        "\u{3000}",
        "\u{2003}",
        "\u{2215}",
        "\u{2044}",
        "\u{ff0f}",
        "\u{337}",
        "\u{338}",
        "\u{300}",
        "\u{301}",
        "\u{36f}",
        "\u{e0100}",
        "\u{e0041}",
        "\u{1f600}",
        "\u{65e5}",
        "\u{633}",
    ]
    .iter()
    .flat_map(|s| s.chars())
    .collect();
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };
    (0..count)
        .map(|_| {
            let n = (next() % 14) as usize;
            (0..n)
                .map(|_| pool[(next() % pool.len() as u64) as usize])
                .collect()
        })
        .collect()
}

#[test]
fn the_two_escapers_agree_with_their_frozen_pre_refactor_copies_on_seeded_strings() {
    let mut mark_escapes = 0;
    for s in seeded_strings(60_000) {
        assert_eq!(
            safe_pieces(&s),
            frozen::safe_pieces(&s),
            "safe_pieces {s:?}"
        );
        assert_eq!(body_flat(&s), frozen::body_flat(&s), "body_flat {s:?}");
        assert_eq!(
            safe_line(&s),
            frozen::safe_pieces(&s).concat(),
            "safe_line {s:?}"
        );
        mark_escapes += usize::from(frozen::body_flat(&s).contains("\\u{30"));
    }
    assert!(
        mark_escapes > 100,
        "the seed must reach mark runs: {mark_escapes}"
    );
}

#[test]
fn the_two_escapers_agree_with_their_frozen_copies_on_every_short_string_of_the_edge_characters() {
    let pieces = [
        "a", "\\", "\n", "\u{200b}", "\u{200c}", "\u{3000}", "\u{2215}", "\u{300}", "\u{301}",
        "\u{302}",
    ];
    for s in short_strings(&pieces) {
        assert_eq!(
            safe_pieces(&s),
            frozen::safe_pieces(&s),
            "safe_pieces {s:?}"
        );
        assert_eq!(body_flat(&s), frozen::body_flat(&s), "body_flat {s:?}");
    }
}

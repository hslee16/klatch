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

use super::*;

const SLASHES: [char; 8] = [
    '\u{2215}', '\u{2044}', '\u{ff0f}', '\u{29f8}', '\u{2f03}', '\u{ff3c}', '\u{337}', '\u{338}',
];

#[test]
fn confusable_slash_is_exactly_the_listed_set() {
    for cp in 0..=0x10ffffu32 {
        if let Some(c) = char::from_u32(cp) {
            assert_eq!(confusable_slash(c), SLASHES.contains(&c), "{cp:x}");
        }
    }
}

#[test]
fn safe_line_and_body_flat_escape_confusable_slashes() {
    for c in SLASHES {
        let want = format!("src\\u{{{:x}}}evil.rs", c as u32);
        assert_eq!(safe_line(&format!("src{c}evil.rs")), want);
        assert_eq!(body_flat(&format!("src{c}evil.rs")), want);
        assert_eq!(safe_clip(&format!("src{c}evil.rs"), 160), want);
    }
    // a real slash stays
    assert_eq!(safe_line("src/evil.rs"), "src/evil.rs");
}

#[test]
fn marks_beyond_the_second_on_one_base_are_escaped() {
    let two = "e\u{301}\u{302}x";
    assert_eq!(safe_line(two), two);
    assert_eq!(body_flat(two), two);
    let three = "e\u{301}\u{302}\u{303}\u{304}x";
    let want = "e\u{301}\u{302}\\u{303}\\u{304}x";
    assert_eq!(safe_line(three), want);
    assert_eq!(body_flat(three), want);
    // the count restarts on the next base
    let again = "e\u{301}\u{302}a\u{301}\u{302}";
    assert_eq!(safe_line(again), again);
}

#[test]
fn real_text_is_untouched() {
    for ok in ["caf\u{e9} e\u{301}", "ti\u{1ebf}ng vi\u{1ec7}t"] {
        assert_eq!(safe_line(ok), ok);
        assert_eq!(body_flat(ok), ok);
    }
    // a body keeps emoji sequences and Persian ZWNJ (a claim path display escapes them, as before)
    for ok in [
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}",
    ] {
        assert_eq!(body_flat(ok), ok);
    }
}

//! The planted claim paths of #1798 (owner decision B), shared by the gateway, passive claim and display tests: paths
//! the first rule (A) refused and B accepts, and the characters B still refuses.

/// The invisible characters B allows in a claim path or reason: ZWNJ, ZWJ, VS16 and the two no-break spaces.
pub(crate) const ALLOWED: [char; 5] = ['\u{200c}', '\u{200d}', '\u{fe0f}', '\u{a0}', '\u{202f}'];

/// Legitimate paths A refused and B accepts, each with the invisible character it carries.
pub(crate) const ACCEPTED: [(&str, char); 8] = [
    // Persian "I want": ZWNJ between the two parts of the word
    (
        "notes/\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}.md",
        '\u{200c}',
    ),
    // a family emoji: man ZWJ woman ZWJ girl
    (
        "img/\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}.png",
        '\u{200d}',
    ),
    // a red heart: U+2764 and variation selector 16
    ("img/\u{2764}\u{fe0f}.png", '\u{fe0f}'),
    // a macOS screenshot name (Ventura and later put U+202F before AM)
    (
        "Desktop/Screenshot 2026-11-29 at 10.15.42\u{202f}AM.png",
        '\u{202f}',
    ),
    // a no-break space between a number and its unit
    ("docs/10\u{a0}km.md", '\u{a0}'),
    // Devanagari with ZWJ (a half form)
    ("src/\u{915}\u{94d}\u{200d}\u{937}.rs", '\u{200d}'),
    // a Japanese input method types U+3000 for a space (#1872)
    ("notes/\u{65e5}\u{672c}\u{3000}\u{8a9e}.md", '\u{3000}'),
    // an ideographic variation selector picks a glyph of a Japanese name (#1872)
    ("notes/\u{845b}\u{e0100}\u{57ce}.md", '\u{e0100}'),
];

/// Characters B still refuses: every bidi control, tags, zero width space, word joiner, the byte order mark, soft
/// hyphen, fillers, invisible operators, deprecated format characters, VS15 and the other variation selectors, spaces
/// other than the plain and no-break ones.
pub(crate) const REFUSED: &[char] = &[
    '\u{202a}',
    '\u{202b}',
    '\u{202c}',
    '\u{202d}',
    '\u{202e}',
    '\u{2066}',
    '\u{2067}',
    '\u{2068}',
    '\u{2069}',
    '\u{200e}',
    '\u{200f}',
    '\u{61c}',
    '\u{e0001}',
    '\u{e0020}',
    '\u{e0041}',
    '\u{e007f}',
    '\u{200b}',
    '\u{2060}',
    '\u{feff}',
    '\u{ad}',
    '\u{3164}',
    '\u{ffa0}',
    '\u{2800}',
    '\u{115f}',
    '\u{2061}',
    '\u{2062}',
    '\u{2063}',
    '\u{2064}',
    '\u{206a}',
    '\u{206b}',
    '\u{206c}',
    '\u{206d}',
    '\u{206e}',
    '\u{206f}',
    '\u{fe0e}',
    '\u{fe00}',
    '\u{180e}',
    '\u{34f}',
    '\u{2000}',
    '\u{200a}',
    '\u{2028}',
    '\u{2029}',
    '\u{1680}',
    '\u{205f}',
    '\u{fff0}',
];

/// The filename spoof of #1798: shown raw it reads as `src/exe.txt`.
pub(crate) const SPOOF: &str = "src/\u{202e}txt.exe";

/// The escape a display writes for `c`.
pub(crate) fn escape(c: char) -> String {
    format!("\\u{{{:x}}}", c as u32)
}

/// One path holding every allowed character, for the display tests.
pub(crate) fn all_allowed() -> String {
    format!("src/a{}b.rs", ALLOWED.iter().collect::<String>())
}

/// Asserts `out` shows every allowed character of `all_allowed` as its escape and none of them raw.
pub(crate) fn assert_allowed_escaped(out: &str) {
    for c in ALLOWED {
        assert!(!out.contains(c), "{c:?} raw in {out:?}");
        assert!(out.contains(&escape(c)), "{c:?} not escaped in {out}");
    }
}

/// A path with a real ZWNJ, and the plain ASCII path that spells its escape (#1798 review of 91d2333c): every view must
/// tell them apart, so a literal backslash is shown as the escape `\u{5c}`.
pub(crate) const REAL_ZWNJ: &str = "src/a\u{200c}.rs";
pub(crate) const LITERAL_ESCAPE: &str = "src/a\\u{200c}.rs";

/// Asserts a view showed `REAL_ZWNJ` (giving `real`) and `LITERAL_ESCAPE` (giving `literal`) differently: the real
/// character as its escape, the literal backslash as `\u{5c}`.
pub(crate) fn assert_told_apart(real: &str, literal: &str) {
    assert_ne!(real, literal, "the two paths look alike");
    assert!(real.contains("a\\u{200c}.rs"), "{real}");
    assert!(
        !real.contains('\u{200c}') && !real.contains("\\u{5c}"),
        "{real:?}"
    );
    assert!(literal.contains("a\\u{5c}u{200c}.rs"), "{literal}");
}

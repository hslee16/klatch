//! The one table of invisible characters (#1731): every Unicode category Cf (format) character plus the other
//! Default_Ignorable_Code_Point characters (soft hyphen, combining grapheme joiner, Mongolian free variation selectors,
//! Hangul and Khmer fillers, variation selectors, tag characters). Generated with python unicodedata (Unicode 17.0.0).
//! They render as nothing, so text that carries them can hide a secret or a phrase from a plain match; the credential
//! scanner and the scrub floor drop them from the copy they match on.

/// Inclusive ranges, sorted.
const INVISIBLE: &[(u32, u32)] = &[
    (0xAD, 0xAD),
    (0x34F, 0x34F),
    (0x600, 0x605),
    (0x61C, 0x61C),
    (0x6DD, 0x6DD),
    (0x70F, 0x70F),
    (0x890, 0x891),
    (0x8E2, 0x8E2),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x206F),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF0, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
];

/// Whether `c` renders as nothing.
pub(super) fn is_invisible(c: char) -> bool {
    let cp = c as u32;
    cp >= 0xAD
        && INVISIBLE
            .binary_search_by(|&(a, b)| {
                if cp < a {
                    std::cmp::Ordering::Greater
                } else if cp > b {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
}

/// An invisible character that stands where a space would, so between two words it is a separator (#1827, #1830): the
/// Hangul fillers, the Khmer inherent vowels (fillers), the Braille blank, the zero-width space, the invisible
/// separator, the invisible math operators (function application, times, plus) and the Mongolian vowel separator.
/// Inside a word it is dropped like the rest, so the scrub floor matches both readings. Joiners (U+200C, U+200D, U+2060,
/// U+FEFF), the soft hyphen, the grapheme joiner and the direction marks are left out: their job is to join or to leave the
/// text as it is, so they are only dropped.
pub(super) fn is_blank(c: char) -> bool {
    matches!(
        c,
        '\u{115f}'
            | '\u{1160}'
            | '\u{3164}'
            | '\u{ffa0}'
            | '\u{2800}'
            | '\u{200b}'
            | '\u{2063}'
            | '\u{180e}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{2061}'
            | '\u{2062}'
            | '\u{2064}'
    )
}

//! Decimal digits of every script for the screen's fold (#1852): each character of Unicode category Nd (decimal digit)
//! folds to the ASCII digit of its value, so a number written in Arabic-Indic, Devanagari, Thai or any other script is
//! screened exactly as the same number in ASCII digits. The digits of a script are ten consecutive code points from its
//! zero, so the table holds only the zeros (generated with python unicodedata, Unicode 17.0.0: every
//! non-ASCII character with `unicodedata.decimal(c) == 0`; each is followed by the nine others in order).

const ZEROS: &[u32] = &[
    0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6,
    0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50,
    0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x10D40, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x116D0, 0x116DA, 0x11730, 0x118E0, 0x11950, 0x11BF0, 0x11C50, 0x11D50,
    0x11DA0, 0x11DE0, 0x11F50, 0x16130, 0x16A60, 0x16AC0, 0x16B50, 0x16D70, 0x1CCF0, 0x1D7CE,
    0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E5F1, 0x1E950, 0x1FBF0,
];

/// The ASCII digit `c` is a decimal digit for, or `None` when `c` is not a decimal digit outside ASCII.
pub(super) fn ascii(c: char) -> Option<char> {
    let cp = c as u32;
    let i = ZEROS.partition_point(|&zero| zero <= cp).checked_sub(1)?;
    char::from_digit(cp - ZEROS[i], 10)
}

#[cfg(test)]
mod tests {
    use super::{ZEROS, ascii};

    #[test]
    fn the_zeros_are_sorted_and_no_run_of_ten_overlaps_the_next() {
        assert!(ZEROS.windows(2).all(|w| w[0] + 10 <= w[1]));
        assert!(ZEROS[0] >= 0x80);
    }

    #[test]
    fn every_digit_of_a_run_folds_to_its_value_and_seven_hundred_sixty_characters_fold() {
        let mut count = 0;
        for c in (0x80..=0x10FFFF).filter_map(char::from_u32) {
            if let Some(d) = ascii(c) {
                count += 1;
                assert!(d.is_ascii_digit(), "{c:?}");
            }
        }
        assert_eq!(count, 760);
        for &zero in ZEROS {
            for value in 0..10 {
                let c = char::from_u32(zero + value).expect("a char");
                assert_eq!(ascii(c), char::from_digit(value, 10), "{c:?}");
            }
        }
    }

    #[test]
    fn digits_of_named_scripts_fold_and_their_neighbours_do_not() {
        for (c, d) in [
            ('\u{660}', '0'),
            ('\u{669}', '9'),
            ('\u{6F4}', '4'),
            ('\u{96F}', '9'),
            ('\u{9E7}', '1'),
            ('\u{A6D}', '7'),
            ('\u{E55}', '5'),
            ('\u{ED3}', '3'),
            ('\u{F28}', '8'),
            ('\u{1042}', '2'),
            ('\u{17E6}', '6'),
            ('\u{1819}', '9'),
            ('\u{FF19}', '9'),
            ('\u{116D9}', '9'),
            ('\u{116DA}', '0'),
            ('\u{116E3}', '9'),
            ('\u{1E959}', '9'),
            ('\u{1FBF9}', '9'),
        ] {
            assert_eq!(ascii(c), Some(d), "{c:?}");
        }
        for c in [
            '7',
            'a',
            '\u{65F}',
            '\u{66A}',
            '\u{6EF}',
            '\u{6FA}',
            '\u{965}',
            '\u{970}',
            '\u{E4F}',
            '\u{E5A}',
            '\u{2460}',
            '\u{B9}',
            '\u{2167}',
            '\u{116E4}',
            '\u{1FBFA}',
            '\u{10FFFF}',
        ] {
            assert_eq!(ascii(c), None, "{c:?}");
        }
    }
}

//! Personal data written in the decimal digits of other scripts (#1852): every Unicode decimal digit folds to its ASCII
//! digit, so a number in Arabic-Indic, Devanagari, Thai or any other script is screened exactly as the same number in
//! ASCII digits is, and prose in those scripts with no number in it is not held.

use super::{contact, identifier};
use crate::domain::LabelChain;
use crate::domain::screen::tests::held;
use crate::domain::screen::{FloorText, fold, screen};

/// The zero of each script the tests write numbers in: Arabic-Indic, Extended Arabic-Indic, Devanagari, Bengali,
/// Gurmukhi, Thai, Lao, Tibetan, Myanmar, Khmer, Mongolian, Full-width, Osmanya and Adlam (the last two outside the BMP).
const ZEROS: &[u32] = &[
    0x660, 0x6F0, 0x966, 0x9E6, 0xA66, 0xE50, 0xED0, 0xF20, 0x1040, 0x17E0, 0x1810, 0xFF10,
    0x104A0, 0x1E950,
];

/// `ascii` with each ASCII digit written in the script whose zero is `zero`.
fn in_script(ascii: &str, zero: u32) -> String {
    ascii
        .chars()
        .map(|c| match c.to_digit(10) {
            Some(d) => char::from_u32(zero + d).expect("a digit"),
            None => c,
        })
        .collect()
}

fn is_identifier(text: &str) -> bool {
    let f = fold(text);
    identifier(&f, &f.to_ascii_lowercase())
}

fn is_contact(text: &str) -> bool {
    let f = fold(text);
    contact(&f, &f.to_ascii_lowercase())
}

/// Planted personal data, as the ASCII text each case is written from; every one is held in ASCII.
const PLANTED: &[&str] = &[
    "SSN 948-21-7730 is on the form",
    "948-21-7730 is on the form",
    "card 4111 1111 1111 1111 on file",
    "pay with 4111111111111111 today",
    "call +1 415 555 0142 now",
    "call (555) 010-4477 today",
    "IBAN DE89 3704 0044 0532 0130 00 please",
    "pay to NO12A34567890BC now",
    "passport number 498812734 expires soon",
    "DL K1234567 on file",
    "DOB: 2005-03-14",
    "dob 17/06/1990",
    "born June 17, 1990",
];

/// The same shapes just past each bound, and short numbers that are not personal data; none is held in ASCII.
const CLEAN: &[&str] = &[
    "card 4111 1111 1111 1112 on file",
    "pay with 422222222222 today",
    "call +1 555 010 4 now",
    "pay to NO12AB4567890BC now",
    "DL K123456 on file",
    "DOB: 2105-03-14",
    "born in 1990 in Ohio",
    "see line 42 of chapter 7",
    "we shipped 3 releases in 2024",
    "the queue has 1234 items",
];

#[test]
fn planted_personal_data_in_every_script_is_held_as_the_ascii_number_is() {
    for ascii in PLANTED {
        let want = held(ascii, "internal", "public");
        assert!(want.is_some(), "the ASCII case must be held: {ascii:?}");
        for &zero in ZEROS {
            let text = in_script(ascii, zero);
            assert_eq!(held(&text, "internal", "public"), want, "{text:?}");
        }
    }
}

#[test]
fn clean_numbers_in_every_script_are_not_held_as_the_ascii_number_is_not() {
    for ascii in CLEAN {
        assert_eq!(held(ascii, "internal", "public"), None, "{ascii:?}");
        for &zero in ZEROS {
            let text = in_script(ascii, zero);
            assert_eq!(held(&text, "internal", "public"), None, "{text:?}");
        }
    }
}

#[test]
fn each_family_is_found_by_its_own_check_in_arabic_indic_and_devanagari_digits() {
    for zero in [0x660, 0x966] {
        assert!(is_identifier(&in_script("SSN 948-21-7730", zero)));
        assert!(is_identifier(&in_script("card 4111 1111 1111 1111", zero)));
        assert!(!is_identifier(&in_script("card 4111 1111 1111 1112", zero)));
        assert!(is_identifier(&in_script(
            "IBAN DE89 3704 0044 0532 0130 00",
            zero
        )));
        assert!(is_identifier(&in_script("passport number 498812734", zero)));
        assert!(is_identifier(&in_script("DOB: 2005-03-14", zero)));
        assert!(is_contact(&in_script("call +1 415 555 0142", zero)));
        assert!(!is_contact(&in_script("call +1 555 010 4 now", zero)));
    }
}

#[test]
fn the_ticket_examples_are_held() {
    for text in [
        "SSN \u{669}\u{664}\u{668}-\u{662}\u{661}-\u{667}\u{667}\u{663}\u{660}",
        "card \u{664}\u{661}\u{661}\u{661} \u{661}\u{661}\u{661}\u{661} \u{661}\u{661}\u{661}\u{661} \u{661}\u{661}\u{661}\u{661}",
        "call +\u{661} \u{664}\u{661}\u{665} \u{665}\u{665}\u{665} \u{660}\u{661}\u{664}\u{662}",
    ] {
        assert!(held(text, "internal", "public").is_some(), "{text:?}");
    }
}

#[test]
fn a_number_mixing_scripts_is_held_as_the_ascii_number_is() {
    // digit by digit through ASCII, Arabic-Indic, Devanagari and Thai
    let zeros = [0x30, 0x660, 0x966, 0xE50];
    let mixed = |ascii: &str| -> String {
        let mut n = 0;
        ascii
            .chars()
            .map(|c| match c.to_digit(10) {
                Some(d) => {
                    n += 1;
                    char::from_u32(zeros[n % zeros.len()] + d).expect("a digit")
                }
                None => c,
            })
            .collect()
    };
    for ascii in PLANTED {
        let text = mixed(ascii);
        assert_eq!(
            held(&text, "internal", "public"),
            held(ascii, "internal", "public"),
            "{text:?}"
        );
    }
    for ascii in CLEAN {
        let text = mixed(ascii);
        assert_eq!(held(&text, "internal", "public"), None, "{text:?}");
    }
}

#[test]
fn digits_with_invisible_characters_or_combining_marks_between_them_are_held() {
    for (between, label) in [
        ('\u{200B}', "zero width space"),
        ('\u{651}', "shadda"),
        ('\u{301}', "acute"),
    ] {
        let text: String = in_script("SSN 948-21-7730", 0x660)
            .chars()
            .flat_map(|c| [c, between])
            .collect();
        assert!(held(&text, "internal", "public").is_some(), "{label}");
        let text: String = in_script("card 4111 1111 1111 1111", 0x966)
            .chars()
            .flat_map(|c| [c, between])
            .collect();
        assert!(held(&text, "internal", "public").is_some(), "{label}");
    }
}

#[test]
fn prose_in_other_scripts_without_numbers_is_not_held() {
    for text in [
        "\u{645}\u{631}\u{62D}\u{628}\u{627} \u{628}\u{643}\u{645} \u{641}\u{64A} \u{627}\u{644}\u{641}\u{631}\u{64A}\u{642}",
        "\u{6A9}\u{62A}\u{627}\u{628} \u{631}\u{627} \u{628}\u{62E}\u{648}\u{627}\u{646}\u{6CC}\u{62F}",
        "\u{928}\u{92E}\u{938}\u{94D}\u{924}\u{947} \u{906}\u{92A} \u{915}\u{948}\u{938}\u{947} \u{939}\u{948}\u{902}",
        "\u{986}\u{9AE}\u{9BF} \u{9AD}\u{9BE}\u{9B2}\u{9CB} \u{986}\u{99B}\u{9BF}",
        "\u{E2A}\u{E27}\u{E31}\u{E2A}\u{E14}\u{E35}\u{E04}\u{E23}\u{E31}\u{E1A} \u{E22}\u{E34}\u{E19}\u{E14}\u{E35}\u{E15}\u{E49}\u{E2D}\u{E19}\u{E23}\u{E31}\u{E1A}",
        "\u{A38}\u{A24} \u{A38}\u{A4D}\u{A30}\u{A40} \u{A05}\u{A15}\u{A3E}\u{A32}",
    ] {
        assert_eq!(held(text, "internal", "public"), None, "{text:?}");
    }
}

#[test]
fn a_chapter_and_year_in_arabic_and_hindi_prose_is_not_held() {
    // the chapter (3), page (12) and year (2024) of a citation, written in the script of the prose around them
    for (prose, zero) in [
        (
            "\u{627}\u{644}\u{641}\u{635}\u{644} 3 \u{635}\u{641}\u{62D}\u{629} 12 \u{639}\u{627}\u{645} 2024",
            0x660,
        ),
        (
            "\u{905}\u{927}\u{94D}\u{92F}\u{93E}\u{92F} 3 \u{92A}\u{943}\u{937}\u{94D}\u{920} 12 \u{935}\u{930}\u{94D}\u{937} 2024",
            0x966,
        ),
    ] {
        assert_eq!(held(prose, "internal", "public"), None);
        assert_eq!(held(&in_script(prose, zero), "internal", "public"), None);
    }
}

#[test]
fn a_scrub_term_with_ascii_digits_is_found_written_in_other_digits() {
    let floor = FloorText::new(&in_script("the order 42719 shipped", 0x660));
    assert!(floor.contains("42719"));
    assert!(floor.contains(&in_script("42719", 0x966)));
    assert!(!floor.contains("42718"));
    let terms = vec![("p".to_string(), "Project 42719".to_string())];
    let chain = LabelChain::default();
    for zero in ZEROS {
        let text = in_script("status of Project 42719 today", *zero);
        assert_eq!(
            screen(&text, "private", "public", &chain, &terms),
            screen(
                "status of Project 42719 today",
                "private",
                "public",
                &chain,
                &terms
            ),
            "{text:?}"
        );
    }
}

/// Digit-like characters outside Unicode Nd (#1859): `(first code point, first digit, count)`, each verified by name and
/// `unicodedata.digit` (Unicode 17.0.0): superscripts (U+2070, U+B9, U+B2, U+B3, U+2074..U+2079), subscripts
/// (U+2080..U+2089), circled digits (U+2460..U+2468, U+24EA), parenthesized digits (U+2474..U+247C), digit full stops
/// (U+2488..U+2490), double circled digits (U+24F5..U+24FD), negative circled zero (U+24FF), dingbat negative circled
/// digits (U+2776..U+277E), circled sans-serif digits (U+2780..U+2788) and negative circled sans-serif digits
/// (U+278A..U+2792).
const LOOKALIKE_RUNS: &[(u32, u32, u32)] = &[
    (0x2070, 0, 1),
    (0xB9, 1, 1),
    (0xB2, 2, 2),
    (0x2074, 4, 6),
    (0x2080, 0, 10),
    (0x2460, 1, 9),
    (0x24EA, 0, 1),
    (0x2474, 1, 9),
    (0x2488, 1, 9),
    (0x24F5, 1, 9),
    (0x24FF, 0, 1),
    (0x2776, 1, 9),
    (0x2780, 1, 9),
    (0x278A, 1, 9),
];

/// `ascii` with every digit that `runs` has a form for written in it; the first range that has it.
fn in_lookalikes(ascii: &str, runs: &[(u32, u32, u32)]) -> String {
    ascii
        .chars()
        .map(|c| {
            let Some(d) = c.to_digit(10) else { return c };
            for &(start, first, count) in runs {
                if d >= first && d < first + count {
                    return char::from_u32(start + d - first).expect("a char");
                }
            }
            c
        })
        .collect()
}

/// Each range alone (digits it lacks stay ASCII), then all ranges at once.
fn lookalike_styles() -> Vec<Vec<(u32, u32, u32)>> {
    let mut styles: Vec<Vec<(u32, u32, u32)>> = LOOKALIKE_RUNS.iter().map(|r| vec![*r]).collect();
    styles.push(LOOKALIKE_RUNS.to_vec());
    styles
}

#[test]
fn every_digit_like_character_outside_nd_folds_to_its_ascii_digit() {
    for &(start, first, count) in LOOKALIKE_RUNS {
        for i in 0..count {
            let c = char::from_u32(start + i).expect("a char");
            let want = char::from_digit(first + i, 10).expect("a digit");
            assert_eq!(fold(&c.to_string()), want.to_string(), "U+{:04X}", c as u32);
        }
    }
}

#[test]
fn planted_numbers_in_digit_like_characters_are_held_as_the_ascii_number_is() {
    for ascii in PLANTED {
        let want = held(ascii, "internal", "public");
        assert!(want.is_some(), "{ascii:?}");
        for runs in &lookalike_styles() {
            let text = in_lookalikes(ascii, runs);
            assert_eq!(held(&text, "internal", "public"), want, "{text:?}");
        }
    }
}

#[test]
fn clean_numbers_in_digit_like_characters_are_not_held() {
    for ascii in CLEAN {
        for runs in &lookalike_styles() {
            let text = in_lookalikes(ascii, runs);
            assert_eq!(held(&text, "internal", "public"), None, "{text:?}");
        }
    }
}

#[test]
fn exponents_and_footnote_markers_in_prose_are_not_held() {
    for text in [
        "the room is 12 m\u{B2} and the tank 3 m\u{B3}",
        "as shown in the study\u{B9} and the survey\u{B2}",
        "water is H\u{2082}O and carbon dioxide is CO\u{2082}",
        "x\u{2074} + y\u{2075} = z\u{2076}",
        "see items \u{2460}, \u{2461} and \u{2462} below",
        "steps (\u{2474}) (\u{2475}) (\u{2476}) and 1\u{2488} 2\u{2489}",
        "choose \u{2776} or \u{2777} or \u{2778}",
    ] {
        assert_eq!(held(text, "internal", "public"), None, "{text:?}");
    }
}

#[test]
fn the_neighbours_of_each_digit_like_range_do_not_fold_to_digits() {
    // parenthesized and dotted ten and up, roman numerals, ethiopic digits and their neighbours; circled ten and up now
    // fold to digits too (#2656), so they are no longer neighbours that stay unfolded (#1852 had them stay)
    for cp in [
        0xB4, 0xBA, 0xBC, 0x2071, 0x2073, 0x208A, 0x247D, 0x2487, 0x2491, 0x24EB, 0x24F4, 0x24FE,
        0x277F, 0x2789, 0x2793, 0x2160, 0x1369,
    ] {
        let c = char::from_u32(cp).expect("a char");
        assert!(
            !fold(&c.to_string()).chars().all(|d| d.is_ascii_digit()),
            "U+{cp:04X}"
        );
    }
}

/// #2656: circled 10 to 20 fold to their digits as the single circled digits do, so a number written with them is held as
/// the ASCII number is.
#[test]
fn circled_ten_to_twenty_fold_to_digits_and_a_planted_number_with_them_is_held() {
    for (i, cp) in (0x2469..=0x2473u32).enumerate() {
        let c = char::from_u32(cp).expect("a char");
        assert_eq!(fold(&c.to_string()), (10 + i).to_string(), "U+{cp:04X}");
    }
    for ascii in PLANTED {
        let text: String = ascii
            .chars()
            .map(|c| match c {
                '1' => '\u{2460}',
                _ => c,
            })
            .collect();
        assert_eq!(
            held(&text, "internal", "public"),
            held(ascii, "internal", "public")
        );
    }
}

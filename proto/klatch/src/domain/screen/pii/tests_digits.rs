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

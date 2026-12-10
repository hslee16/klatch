//! The normalised copy the scrub floor matches on (#1731): invisible characters, combining marks, letter forms that NFKC
//! maps to ASCII, lookalike letters, case, and the floor's two views of a text.

use super::super::credentials::strip_invisible;
use super::folding::fold_lower;
use super::tests_fold_data::{NFKC_MULTI, NFKC_RUNS};
use super::*;

/// Every Unicode category Cf character plus the Default_Ignorable_Code_Point ranges, as inclusive ranges, generated with
/// python unicodedata (Unicode 17.0.0). This is a second copy on purpose: the table in `domain/invisible.rs` is checked
/// against it, first and last of every range and the characters just outside.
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

fn ch(cp: u32) -> String {
    char::from_u32(cp).unwrap().to_string()
}

fn listed(cp: u32) -> bool {
    INVISIBLE.iter().any(|&(a, b)| (a..=b).contains(&cp))
}

#[test]
fn every_invisible_character_is_dropped_and_the_edges_are_not() {
    for &(a, b) in INVISIBLE {
        for cp in [a, b, a + (b - a) / 2] {
            let s = format!("x{}y", ch(cp));
            assert_eq!(strip_invisible(&s), "xy", "{cp:x}");
        }
        for cp in [a - 1, b + 1] {
            if !listed(cp) && char::from_u32(cp).is_some() {
                let s = ch(cp);
                assert_eq!(strip_invisible(&s), s, "{cp:x} just outside a range");
            }
        }
    }
    // the exact list the ticket and the review name
    for cp in [
        0x200B, 0x200C, 0x200D, 0x2060, 0xFEFF, 0xAD, 0x34F, 0x180E, 0x115F, 0x1160, 0x3164,
        0xFFA0, 0x17B4, 0x17B5, 0xFE00, 0xFE0F, 0xE0100, 0xE01EF, 0xE0000, 0xE007F,
    ] {
        assert!(listed(cp), "{cp:x}");
        assert_eq!(strip_invisible(&ch(cp)), "", "{cp:x}");
    }
}

#[test]
fn ordinary_characters_survive_the_invisible_drop() {
    for s in [
        "abc XYZ 019",
        "caf\u{e9}",
        "\u{65e5}\u{672c}",
        "\u{1f680}",
        "\u{430}\u{3b1}",
        "a\u{300}",
        "\u{ff21}",
    ] {
        assert_eq!(strip_invisible(s), s);
    }
}

#[test]
fn combining_marks_are_dropped_from_the_matching_copy() {
    for cp in [0x300, 0x301, 0x36F, 0x20D0, 0x20F0, 0xFE20, 0xFE2F] {
        assert_eq!(fold(&format!("e{}x", ch(cp))), "ex", "{cp:x}");
    }
    // outside the marks nothing is dropped: U+0370 is a letter, U+20CF is unassigned, U+2100 is a symbol
    for cp in [0x370, 0x20CF, 0x2100, 0xFE30] {
        assert_ne!(fold(&format!("e{}x", ch(cp))), "ex", "{cp:x}");
    }
    assert_eq!(
        fold("caf\u{e9}"),
        "caf\u{e9}",
        "the screen's fold does not decompose; the floor's copies do (#2604)"
    );
}

#[test]
fn every_letter_form_nfkc_maps_to_ascii_is_folded() {
    let mut n = 0;
    for &(first, ascii) in NFKC_RUNS {
        for (i, want) in ascii.chars().enumerate() {
            let cp = first + i as u32;
            assert_eq!(fold(&ch(cp)), want.to_string(), "{cp:x}");
            n += 1;
        }
    }
    assert!(n > 1000, "{n}");
}

#[test]
fn every_compatibility_letter_form_nfkc_maps_to_several_ascii_characters_is_folded() {
    for &(cp, ascii) in NFKC_MULTI {
        assert_eq!(fold(&ch(cp)), ascii, "{cp:x}");
        assert_eq!(fold_lower(&ch(cp)), ascii.to_lowercase(), "{cp:x}");
    }
    assert!(NFKC_MULTI.len() > 100, "{}", NFKC_MULTI.len());
}

/// #2656: every character whose NFKC form is two or more ASCII digits and nothing else (circled 10 to 50) folds to those digits.
/// The set is computed from NFKC here, so a character a later Unicode version adds is caught.
fn all_digit_nfkc_forms() -> Vec<(char, String)> {
    use unicode_normalization::UnicodeNormalization;
    (0x80..0x11_0000u32)
        .filter_map(char::from_u32)
        .filter_map(|c| {
            let n: String = c.to_string().nfkc().collect();
            (n.len() >= 2 && n.chars().all(|d| d.is_ascii_digit())).then_some((c, n))
        })
        .collect()
}

#[test]
fn every_all_digit_nfkc_form_folds_to_its_digits() {
    let forms = all_digit_nfkc_forms();
    assert!(forms.len() >= 41, "{}", forms.len());
    for (c, digits) in &forms {
        assert_eq!(fold(&c.to_string()), *digits, "{:x}", *c as u32);
        assert_eq!(fold_lower(&c.to_string()), *digits, "{:x}", *c as u32);
    }
}

#[test]
fn a_circled_number_cannot_hide_digits_of_a_private_term() {
    for (c, digits) in all_digit_nfkc_forms() {
        let term = format!("acct{digits}x");
        assert!(hits(&format!("say acct{c}x now"), &term), "{:x}", c as u32);
        assert!(
            hits(&format!("say {term} now"), &format!("acct{c}x")),
            "{:x}",
            c as u32
        );
    }
    assert!(!hits("say acct\u{2469}x now", "acct11x"));
}

#[test]
fn a_ligature_or_numeral_cannot_hide_letters_in_a_word() {
    assert_eq!(fold_lower("con\u{FB01}dential"), "confidential");
    assert_eq!(fold_lower("A\u{2160}\u{2122}"), "aitm");
    assert_eq!(fold_lower("\u{FB00}\u{FB06}"), "ffst");
}

#[test]
fn each_block_of_letter_forms_is_folded_first_and_last() {
    // (first, last, expected first, expected last)
    for (a, b, x, y) in [
        (0x1D400, 0x1D433, "A", "z"), // bold, upper then lower
        (0x1D5A0, 0x1D5D3, "A", "z"), // sans
        (0x1D670, 0x1D6A3, "A", "z"), // monospace
        (0x1D7CE, 0x1D7D7, "0", "9"), // bold digits
        (0x1D7F6, 0x1D7FF, "0", "9"), // monospace digits
        (0x24B6, 0x24E9, "A", "z"),   // circled
        (0x249C, 0x24B5, "a", "z"),   // parenthesised
        (0x1F130, 0x1F149, "A", "Z"), // squared
        (0xFF21, 0xFF3A, "A", "Z"),   // full-width capitals
        (0xFF41, 0xFF5A, "a", "z"),   // full-width small
    ] {
        assert_eq!(fold(&ch(a)), x, "{a:x}");
        assert_eq!(fold(&ch(b)), y, "{b:x}");
        if NFKC_MULTI.iter().all(|&(cp, _)| cp != b + 1) {
            assert_eq!(
                fold(&ch(b + 1)).chars().count(),
                1,
                "just past the block is one character"
            );
        }
    }
    assert_eq!(fold("\u{ff0e}"), ".", "the full-width full stop");
    assert_eq!(fold("\u{ff3f}\u{ff0d}"), "_-");
    assert_ne!(
        fold(&ch(0x1D6A4)),
        "A",
        "dotless i is not a letter of the block"
    );
}

#[test]
fn negative_circled_negative_squared_regional_indicator_and_lisu_letters_are_folded() {
    // #1829: forms NFKC does not map
    for (first, last) in [(0x1F150, 0x1F169), (0x1F170, 0x1F189), (0x1F1E6, 0x1F1FF)] {
        assert_eq!(fold(&ch(first)), "A", "{first:x}");
        assert_eq!(fold(&ch(last)), "Z", "{last:x}");
        assert_eq!(fold(&ch(first + 16)), "Q", "{first:x} q");
        for cp in [first - 1, last + 1] {
            assert_ne!(fold(&ch(cp)).chars().count(), 0, "{cp:x}");
            assert_ne!(fold(&ch(cp)), "A", "{cp:x} just outside");
        }
    }
    let lisu = "\u{a4ee}\u{a4d0}\u{a4da}\u{a4d3}\u{a4f0}\u{a4f2}\u{a4d6}\u{a4d7}\u{a4e2}\u{a4e3}\u{a4f3}\u{a4f4}\u{a4eb}\u{a4ec}\u{a4ea}";
    assert_eq!(fold(lisu).to_lowercase(), "abcdelgksrouxyw");
    // every Lisu letter confusables.txt (18.0.0) maps to one ASCII letter, and no other Lisu letter changes
    let mapped = [
        (0xA4D0, "B"),
        (0xA4D1, "P"),
        (0xA4D2, "d"),
        (0xA4D3, "D"),
        (0xA4D4, "T"),
        (0xA4D6, "G"),
        (0xA4D7, "K"),
        (0xA4D9, "J"),
        (0xA4DA, "C"),
        (0xA4DC, "Z"),
        (0xA4DD, "F"),
        (0xA4DF, "M"),
        (0xA4E0, "N"),
        (0xA4E1, "L"),
        (0xA4E2, "S"),
        (0xA4E3, "R"),
        (0xA4E6, "V"),
        (0xA4E7, "H"),
        (0xA4EA, "W"),
        (0xA4EB, "X"),
        (0xA4EC, "Y"),
        (0xA4EE, "A"),
        (0xA4F0, "E"),
        (0xA4F2, "l"),
        (0xA4F3, "O"),
        (0xA4F4, "U"),
    ];
    for cp in 0xA4D0..=0xA4F7 {
        match mapped.iter().find(|m| m.0 == cp) {
            Some((_, want)) => assert_eq!(fold(&ch(cp)), *want, "{cp:x}"),
            None => assert_eq!(fold(&ch(cp)), ch(cp), "{cp:x} stays"),
        }
    }
    // a term spelled in these forms is found, in a flag run, with no space between
    assert!(hits(
        "\u{1f1f6}\u{1f1fa}\u{1f1f4}\u{1f1f0}\u{1f1f0}\u{1f1e6}",
        "quokka"
    ));
    assert!(hits(
        "\u{1f160}\u{1f1fa}\u{1f17e}\u{1f17a}\u{1f17a}\u{1f150} x",
        "quokka"
    ));
    assert!(hits("\u{a4d1}\u{a4f3}\u{a4d1}", "pop"));
}

#[test]
fn small_capitals_and_latin_lookalikes_are_folded() {
    let caps = "\u{1d00}\u{299}\u{1d04}\u{1d05}\u{1d07}\u{a730}\u{262}\u{29c}\u{26a}\u{1d0a}\u{1d0b}\u{29f}\u{1d0d}\u{274}\u{1d0f}\u{1d18}\u{a7af}\u{280}\u{a731}\u{1d1b}\u{1d1c}\u{1d20}\u{1d21}\u{28f}\u{1d22}";
    assert_eq!(fold(caps), "abcdefghijklmnopqrstuvwxyz".replace('x', ""));
    assert_eq!(fold("\u{251}\u{138}"), "ak");
}

#[test]
fn more_lookalikes_inside_a_latin_word_are_folded() {
    assert_eq!(fold("p\u{585}p"), "pop"); // Armenian oh
    assert_eq!(fold("\u{51b}uokka"), "quokka"); // Cyrillic qa
    assert_eq!(fold("\u{51d}in"), "win"); // Cyrillic we
    // a word with no Latin letter is left alone (conservative, #1822)
    assert_eq!(fold("\u{585}\u{585}"), "\u{585}\u{585}");
}

#[test]
fn the_latin_test_runs_after_the_width_and_math_folds_and_looks_at_the_whole_word() {
    // full-width q then Cyrillic letters: mixed script once the width fold has run
    assert_eq!(fold("\u{ff51}\u{43e}\u{43a}\u{43a}\u{430}"), "qokka");
    // math bold q then Cyrillic
    assert_eq!(fold("\u{1d42a}\u{43e}\u{43a}\u{43a}\u{430}"), "qokka");
    // the word begins with a lookalike, a Latin letter comes later
    assert_eq!(fold("\u{440}op"), "pop");
}

#[test]
fn full_width_capitals_and_punctuation_are_folded() {
    assert_eq!(
        fold("\u{ff31}\u{ff35}\u{ff2f}\u{ff2b}\u{ff2b}\u{ff21}\u{ff0e}\u{ff29}\u{ff2e}"),
        "QUOKKA.IN"
    );
}

fn hits(text: &str, term: &str) -> bool {
    FloorText::new(text).contains(term)
}

#[test]
fn the_floor_lowercases_with_unicode_rules_on_text_and_term() {
    assert!(hits("CAFÉ", "café"));
    assert!(hits("CA\u{200b}FÉ", "Café"));
    assert!(hits("caf\u{e9}", "CAFÉ"));
    // Turkish capital I with dot lowercases to i and a combining dot, which is dropped
    assert!(hits("qu\u{130}kka", "quikka"));
    assert!(hits("quikka", "QU\u{130}KKA"));
}

#[test]
fn the_plain_test_still_finds_a_term_the_fold_would_change() {
    // the term is a Cyrillic word; in the text it sits in a word that also has Latin letters, where the fold rewrites it
    assert!(hits("x\u{440}\u{43e}\u{440}", "\u{440}\u{43e}\u{440}"));
    assert!(!hits("x\u{440}\u{43e}\u{441}", "\u{440}\u{43e}\u{440}"));
}

#[test]
fn the_floor_matches_a_term_through_combining_marks_and_math_letters() {
    assert!(hits("quo\u{301}kka", "quokka"));
    assert!(hits("\u{1d42a}uokka", "quokka"));
    assert!(hits("q\u{24e4}okka", "quokka"));
    assert!(!hits("quokk", "quokka"));
}

#[test]
fn every_nonspacing_and_enclosing_mark_is_dropped() {
    for cp in [
        0x483, 0x489, 0x5b4, 0x64b, 0x93c, 0xe31, 0x1ab0, 0x1abe, 0x1dc4, 0x1dff, 0x20d0, 0x302a,
        0xfe20, 0x1d167, 0xe0100,
    ] {
        assert_eq!(fold(&format!("po{}p", ch(cp))), "pop", "{cp:x}");
        assert!(hits(&format!("po{}p", ch(cp)), "pop"), "{cp:x}");
    }
    // spacing combining marks and ordinary letters stay
    for cp in [0x903, 0x1d165, 0x4e2d, 0x61] {
        assert_ne!(fold(&format!("po{}p", ch(cp))), "pop", "{cp:x}");
    }
}

#[test]
fn capital_lookalikes_are_folded_in_a_latin_word() {
    for (text, term) in [
        ("\u{51c}eb", "web"),
        ("\u{51a}uery", "query"),
        ("\u{555}pen", "open"),
        ("\u{39d}one", "none"),
        ("\u{3a5}es", "yes"),
        ("\u{500}og", "dog"),
        ("\u{4ae}ou", "you"),
    ] {
        assert!(hits(text, term), "{text:?} {term}");
    }
    // an all-lookalike word has no Latin letter, so `fold` leaves it, but the floor reads it as the term in full (#1822)
    assert!(hits("\u{51c}\u{51c}", "ww"));
    assert!(!hits("\u{51c}\u{51c}\u{43b}", "ww"));
}

#[test]
fn a_word_of_only_combining_marks_between_two_words_leaves_one_space() {
    assert_eq!(fold("Caf\u{e9} \u{301} Noir"), "Caf\u{e9} Noir");
    assert!(hits("Caf\u{e9} \u{301} Noir", "Caf\u{e9} Noir"));
}

#[test]
fn a_non_latin_term_is_found_through_latin_lookalikes() {
    // privet: Cyrillic p-r-i-v-e-t with the Cyrillic er and ie swapped for Latin p and e
    let term = "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}";
    assert!(hits("x \u{43f}p\u{438}\u{432}e\u{442} y", term));
    assert!(hits(term, term));
    assert!(!hits("privet", term));
    assert!(!hits("\u{43f}\u{440}\u{438}", term));
    // a Cyrillic term is not matched by the Latin text its lookalikes spell
    assert!(!hits("kot", "\u{43a}\u{43e}\u{442}"));
}

#[test]
fn a_whole_word_of_only_lookalikes_is_the_term_in_full_and_nothing_less() {
    // #1822: Cyrillic er, o, er is `pop`; the fold leaves the word alone, the floor still reads it as the term
    assert_eq!(fold("\u{440}\u{43e}\u{440}"), "\u{440}\u{43e}\u{440}");
    assert!(hits("\u{440}\u{43e}\u{440}", "pop"));
    assert!(hits("a \u{420}\u{41e}\u{420}, b", "pop"));
    assert!(hits("\u{3c1}\u{3bf}\u{3c1}", "pop")); // Greek rho, omicron, rho
    assert!(hits(
        "\u{43a}\u{43e}\u{442}\u{430} \u{43a}\u{43e}\u{442}",
        "kot"
    ));
    // a longer word, a prefix or a suffix that is not a word break, other letters
    assert!(!hits("\u{440}\u{43e}\u{440}\u{430}", "pop"));
    assert!(!hits("\u{43f}\u{440}\u{43e}\u{440}", "pop"));
    assert!(!hits("\u{440}\u{43e}\u{43b}", "pop"));
    // a multi-word term needs each word in full
    assert!(!hits(
        "\u{43a}\u{43e}\u{442} \u{43e}\u{43d}\u{430}",
        "kot ona"
    ));
}

#[test]
fn a_blank_rendering_separator_between_words_reads_as_a_space() {
    for cp in [0x3164, 0xFFA0, 0x2800, 0x115F, 0x1160] {
        let c = ch(cp);
        assert!(
            hits(&format!("Caf\u{e9}{c}Noir"), "Caf\u{e9} Noir"),
            "{cp:x}"
        );
        assert!(
            hits(&format!("caf\u{e9}{c}{c} {c}NOIR"), "Caf\u{e9} Noir"),
            "{cp:x} runs"
        );
        // inside a word it is still dropped, so a one-word term is found
        assert!(
            hits(&format!("qu{c}okka"), "quokka"),
            "{cp:x} inside a word"
        );
        // and a different second word is not a match
        assert!(
            !hits(&format!("Caf\u{e9}{c}Bar"), "Caf\u{e9} Noir"),
            "{cp:x}"
        );
    }
    // joiners and other invisible characters still join, not separate (#1830 reads only separators as a space)
    for cp in [0x200C, 0x200D, 0x2060, 0xFEFF, 0xAD, 0x34F, 0x200E] {
        let c = ch(cp);
        assert!(
            !hits(&format!("Caf\u{e9}{c}Noir"), "Caf\u{e9} Noir"),
            "{cp:x}"
        );
        assert!(
            hits(&format!("Caf\u{e9}{c}Noir"), "Caf\u{e9}Noir"),
            "{cp:x}"
        );
    }
}

#[test]
fn a_zero_width_separator_between_words_reads_as_a_space_and_still_joins() {
    for cp in [0x200B, 0x2063, 0x180E] {
        let c = ch(cp);
        // as a space: the multi-word term is found
        assert!(
            hits(&format!("Caf\u{e9}{c}Noir"), "Caf\u{e9} Noir"),
            "{cp:x}"
        );
        assert!(
            hits(&format!("CAF\u{c9}{c}{c} {c}NOIR"), "Caf\u{e9} Noir"),
            "{cp:x} runs"
        );
        // dropped: the joined term is still found, and a one-word term split inside the word
        assert!(
            hits(&format!("Caf\u{e9}{c}Noir"), "Caf\u{e9}Noir"),
            "{cp:x} joined"
        );
        assert!(
            hits(&format!("qu{c}okka"), "quokka"),
            "{cp:x} inside a word"
        );
        // a different second word is not a match
        assert!(
            !hits(&format!("Caf\u{e9}{c}Bar"), "Caf\u{e9} Noir"),
            "{cp:x}"
        );
    }
    assert!(denied("Caf\u{e9}\u{200b}Noir", "Caf\u{e9} Noir"));
}

#[test]
fn a_term_of_only_blank_characters_matches_nothing_and_a_spaced_term_is_folded() {
    assert!(!hits("a\u{3164}b c", "\u{2800}"));
    assert!(!hits("ab", "\u{3164}"));
    assert!(hits("Caf\u{e9}\u{3164}Noir", "CAF\u{c9}   noir"));
}

/// Every character the floor reads as a word separator (`invisible::is_blank`), by code point.
const SEPARATORS: [u32; 13] = [
    0x115F, 0x1160, 0x3164, 0xFFA0, 0x2800, 0x200B, 0x2063, 0x180E, 0x17B4, 0x17B5, 0x2061, 0x2062,
    0x2064,
];

#[test]
fn a_listed_term_with_a_blank_separator_matches_plain_spaced_text_and_the_other_way_round() {
    for cp in SEPARATORS {
        let c = ch(cp);
        let term = format!("cafe{c}noir");
        assert!(hits("see cafe noir here", &term), "{cp:x} plain spaced");
        assert!(hits("see CAFE   Noir here", &term), "{cp:x} case, runs");
        assert!(hits("cafe\nnoir", &term), "{cp:x} line break");
        assert!(hits(&format!("cafe{c}noir"), &term), "{cp:x} same blank");
        assert!(hits("cafe\u{3164}noir", &term), "{cp:x} another blank");
        assert!(hits("cafenoir", &term), "{cp:x} joined");
        assert!(
            hits("cafe noir", &format!("cafe{c}{c} {c}noir")),
            "{cp:x} runs in the term"
        );
        // a different second word is still not a match
        assert!(!hits("cafe bar noir", &term), "{cp:x} other words");
        assert!(!hits("cafe", &term), "{cp:x} one word");
        // the floor and the judge agree
        assert!(denied("see cafe noir here", &term), "{cp:x} judge");
    }
}

fn judged(text: &str, term: &str, to: &str) -> Option<Screened> {
    let terms = vec![("c".to_string(), term.to_string())];
    screen(text, "private", to, &LabelChain::default(), &terms)
}

fn denied(text: &str, term: &str) -> bool {
    judged(text, term, "public") == Some(Screened::Deny("scrub:c".into()))
}

#[test]
fn the_judge_denies_what_the_floor_matches_and_no_less() {
    // Unicode case, a filler read as a space, a non-Latin term through Latin lookalikes, a term found only as written
    assert!(denied("see CAF\u{c9} NOIR here", "Caf\u{e9} Noir"));
    assert!(denied("Caf\u{e9}\u{3164}Noir", "Caf\u{e9} Noir"));
    assert!(denied(
        "x \u{43f}p\u{438}\u{432}e\u{442} y",
        "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}"
    ));
    assert!(denied("x\u{440}\u{43e}\u{440}", "\u{440}\u{43e}\u{440}"));
    // what the judge matched before still matches
    assert!(denied(
        "quill\u{200b}feather\nLOGISTICS",
        "Quillfeather Logistics"
    ));
    // and it stays a floor on the label: the same text toward a private room is not denied, a miss is not denied
    assert_eq!(judged("CAF\u{c9} NOIR", "Caf\u{e9} Noir", "private"), None);
    assert_eq!(judged("caf\u{e9} bar", "Caf\u{e9} Noir", "public"), None);
}

#[test]
fn a_reversed_term_is_still_only_a_hold() {
    assert_eq!(
        judged("scitsigol rehtaeflliuq", "Quillfeather Logistics", "public"),
        Some(Screened::Hold("scrub:c:reversed".into()))
    );
}

#[test]
fn reversal_needs_six_characters_and_reads_the_term_folded() {
    // a five-character term that is a word backwards is not held; six is
    assert_eq!(judged("the devil", "lived", "public"), None);
    assert_eq!(
        judged("a drawer", "reward", "public"),
        Some(Screened::Hold("scrub:c:reversed".into()))
    );
    // the term is folded (runs of spaces collapse) before it is reversed
    assert_eq!(
        judged(
            "scitsigol rehtaeflliuq",
            "Quillfeather   Logistics",
            "public"
        ),
        Some(Screened::Hold("scrub:c:reversed".into()))
    );
}

/// #2625: a ligature, roman numeral or trade mark sign no longer hides letters of a private term.
#[test]
fn a_compatibility_letter_form_cannot_hide_a_private_term() {
    assert!(hits("say con\u{FB01}dential now", "confidential"));
    assert!(hits("say confidential now", "con\u{FB01}dential"));
    assert!(hits("say acme\u{2122} now", "acmetm"));
    assert!(!hits("say con\u{FB01}x now", "confidential"));
}

/// #2604: a private term written with a precomposed accented letter was bypassed by typing the accent as a separate
/// combining mark (or the reverse); both sides are now normalised (NFD, then the marks are dropped).
#[test]
fn a_precomposed_term_and_a_decomposed_text_match_both_ways() {
    for (text, term) in [
        ("say cafe\u{301} now", "caf\u{e9}"),
        ("say caf\u{e9} now", "cafe\u{301}"),
        ("say cafe\u{301} now", "cafe\u{301}"),
        ("say CAFE\u{301} now", "caf\u{e9}"),
        ("say na\u{ef}ve", "nai\u{308}ve"),
        ("say \u{1e9b}\u{323}x", "s\u{323}x"),
        ("say \u{c5}ngstr\u{f6}m", "A\u{30a}ngstro\u{308}m"),
        ("say \u{ac00}\u{11a8}", "\u{1100}\u{1161}\u{11a8}"),
    ] {
        assert!(hits(text, term), "{text:?} {term:?}");
    }
    assert!(!hits("say caf now", "caf\u{e9}x"));
}

/// #2604: the choice is NFD, for the floor's copies only. NFKD would turn the enclosed letters the fold already maps to
/// one letter into "(a)", break the digit rules and change the injection excerpts, and NFKC composes an accent back.
/// What NFD does not map (a ligature such as U+FB01) is folded by `letterforms_multi` (#2625).
#[test]
fn the_floor_copies_decompose_but_the_screen_fold_does_not() {
    assert_eq!(fold("caf\u{e9}"), "caf\u{e9}");
    assert_eq!(fold_lower("CAF\u{c9}"), "cafe");
    assert_eq!(fold_lower("\u{249c}b"), "ab");
    assert_eq!(fold_lower("\u{438}\u{306}"), "\u{438}");
    assert_eq!(fold_lower("\u{439}"), "\u{438}");
}

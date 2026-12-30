//! Blank and zero-width separators between the words of a private term (#1830).

use super::*;

fn blank_reads_as_space(cp: u32) {
    let c = ch(cp);
    let spaced = format!("Caf\u{e9}{c}Noir");
    let runs = format!("caf\u{e9}{c}{c} {c}NOIR");
    let inside = format!("qu{c}okka");
    each_hits(&[
        (&spaced, "Caf\u{e9} Noir"),
        (&runs, "Caf\u{e9} Noir"),
        // inside a word it is still dropped, so a one-word term is found
        (&inside, "quokka"),
    ]);
    // and a different second word is not a match
    none_hits(&[(&format!("Caf\u{e9}{c}Bar"), "Caf\u{e9} Noir")]);
}

fn joiner_still_joins(cp: u32) {
    let text = format!("Caf\u{e9}{}Noir", ch(cp));
    none_hits(&[(&text, "Caf\u{e9} Noir")]);
    each_hits(&[(&text, "Caf\u{e9}Noir")]);
}

fn zero_width_reads_as_space_and_joins(cp: u32) {
    let c = ch(cp);
    let spaced = format!("Caf\u{e9}{c}Noir");
    let runs = format!("CAF\u{c9}{c}{c} {c}NOIR");
    let inside = format!("qu{c}okka");
    each_hits(&[
        // as a space: the multi-word term is found
        (&spaced, "Caf\u{e9} Noir"),
        (&runs, "Caf\u{e9} Noir"),
        // dropped: the joined term is still found, and a one-word term split inside the word
        (&spaced, "Caf\u{e9}Noir"),
        (&inside, "quokka"),
    ]);
    // a different second word is not a match
    none_hits(&[(&format!("Caf\u{e9}{c}Bar"), "Caf\u{e9} Noir")]);
}

#[test]
fn a_blank_rendering_separator_between_words_reads_as_a_space() {
    for cp in [0x3164, 0xFFA0, 0x2800, 0x115F, 0x1160] {
        blank_reads_as_space(cp);
    }
    // joiners and other invisible characters still join, not separate (#1830 reads only separators as a space)
    for cp in [0x200C, 0x200D, 0x2060, 0xFEFF, 0xAD, 0x34F, 0x200E] {
        joiner_still_joins(cp);
    }
}

#[test]
fn a_zero_width_separator_between_words_reads_as_a_space_and_still_joins() {
    for cp in [0x200B, 0x2063, 0x180E] {
        zero_width_reads_as_space_and_joins(cp);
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

fn blank_in_a_term_matches(cp: u32) {
    let c = ch(cp);
    let term = format!("cafe{c}noir");
    each_hits(&[
        ("see cafe noir here", &term),
        ("see CAFE   Noir here", &term),
        ("cafe\nnoir", &term),
        (&format!("cafe{c}noir"), &term),
        ("cafe\u{3164}noir", &term),
        ("cafenoir", &term),
        ("cafe noir", &format!("cafe{c}{c} {c}noir")),
    ]);
    // a different second word is still not a match
    none_hits(&[("cafe bar noir", &term), ("cafe", &term)]);
    // the floor and the judge agree
    assert!(denied("see cafe noir here", &term), "{cp:x} judge");
}

#[test]
fn a_listed_term_with_a_blank_separator_matches_plain_spaced_text_and_the_other_way_round() {
    for cp in SEPARATORS {
        blank_in_a_term_matches(cp);
    }
}

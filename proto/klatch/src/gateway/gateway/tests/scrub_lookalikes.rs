//! The scrub floor sees through disguises (#1731): the text is normalised in a copy for matching only, so what is
//! stored and delivered is untouched. Each evasion the ticket lists is refused; ordinary text that is not a match is not.

use super::*;

fn with_term(term: &str) -> Gateway<SpyStore> {
    let g = open();
    g.admin_add_scrub_term(&admin(), "codename", term).unwrap();
    g
}

fn refused_as_scrub(g: &Gateway<SpyStore>, text: &str) -> bool {
    match g.post(&alice(), "r", text) {
        Err(e) => rule_of(e) == "scrub:codename",
        Ok(_) => false,
    }
}

#[test]
fn a_cyrillic_lookalike_letter_inside_a_latin_word_is_caught() {
    let g = with_term("Quillfeather Logistics");
    assert!(refused_as_scrub(
        &g,
        "ship via Quillfeather L\u{43e}gistics"
    ));
    assert!(refused_as_scrub(
        &g,
        "ship via Quillfe\u{430}ther Logistics"
    ));
}

#[test]
fn a_greek_lookalike_letter_inside_a_latin_word_is_caught() {
    let g = with_term("quokka");
    assert!(refused_as_scrub(&g, "the qu\u{3bf}kka plan"));
}

#[test]
fn an_invisible_format_character_inside_the_term_is_caught() {
    let g = with_term("quokka.internal");
    for ch in ['\u{200b}', '\u{200d}', '\u{feff}', '\u{ad}', '\u{2060}'] {
        assert!(
            refused_as_scrub(&g, &format!("host quo{ch}kka.internal")),
            "{:x}",
            ch as u32
        );
    }
}

#[test]
fn a_line_break_or_extra_space_between_words_is_caught() {
    let g = with_term("project falcon");
    for sep in ["\n", "\r\n", "  ", "\t", " \n \n ", "\u{2028}", "\u{a0}"] {
        assert!(
            refused_as_scrub(&g, &format!("about project{sep}falcon today")),
            "{sep:?}"
        );
    }
}

#[test]
fn a_full_width_letter_is_caught() {
    let g = with_term("quokka");
    assert!(refused_as_scrub(&g, "the \u{ff51}uokka plan"));
}

#[test]
fn a_listed_term_with_extra_spaces_still_matches_single_spaced_text() {
    let g = with_term("project   falcon");
    assert!(refused_as_scrub(&g, "project falcon"));
}

#[test]
fn the_check_endpoint_agrees_with_the_floor() {
    let g = with_term("project falcon");
    assert!(g.scrub_check(&alice(), "project\u{200b}\nfalcon").unwrap());
    assert!(!g.scrub_check(&alice(), "project plan").unwrap());
}

#[test]
fn ordinary_text_is_not_refused() {
    let g = with_term("quokka.internal");
    for text in [
        "caf\u{e9} cr\u{e8}me br\u{fb}l\u{e9}e, na\u{ef}ve fa\u{e7}ade",
        "ship it \u{1f680}\u{1f389} now",
        "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30c6}\u{30b9}\u{30c8} \u{4e2d}\u{6587}\u{6d4b}\u{8bd5} \u{d55c}\u{ad6d}\u{c5b4}",
        "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442} \u{43c}\u{438}\u{440}, \u{3b3}\u{3b5}\u{3b9}\u{3b1} \u{3c3}\u{3bf}\u{3c5}",
        "a quokka is small; the internal docs are on the wiki",
        "quo kka.internal",
        "quokka . internal",
        "quokka\u{2e}\u{200b}\u{2e}internal",
    ] {
        assert!(g.post(&alice(), "r", text).is_ok(), "{text:?}");
    }
}

#[test]
fn a_lookalike_letter_in_a_word_that_is_not_a_match_is_not_refused() {
    let g = with_term("falcon");
    for text in [
        // lookalike in a different word
        "fal\u{441}rum is not the listed word",
        "the \u{43e}ther plan",
        // a Cyrillic word with no Latin letter in it is left alone
        "\u{444}\u{430}\u{43b}\u{43a}\u{43e}\u{43d} is Russian for it",
        // a space inside a word splits it
        "fa lcon",
    ] {
        assert!(g.post(&alice(), "r", text).is_ok(), "{text:?}");
    }
}

#[test]
fn a_refusal_through_a_disguise_does_not_echo_the_text() {
    let g = with_term("quokka.internal");
    let err = g
        .post(&alice(), "r", "host qu\u{200b}\u{43e}kka.internal")
        .unwrap_err();
    let msg = format!("{err} {err:?}");
    let log = format!("{:?}", g.admin_refusals(&admin(), 5).unwrap());
    for s in [&msg, &log] {
        assert!(!s.to_lowercase().contains("quokka"), "{s}");
        assert!(!s.contains('\u{200b}') && !s.contains('\u{43e}'), "{s}");
    }
}

#[test]
fn a_clean_post_is_stored_as_posted() {
    let g = open();
    g.post(&alice(), "r", "a\u{200b}b\nc  d").unwrap();
    let tail = g.tail(&alice(), "r", (0, 10)).unwrap();
    assert_eq!(tail.len(), 1);
    assert!(format!("{tail:?}").contains("a\\u{200b}b\\nc  d"));
}

#[test]
fn a_term_made_only_of_invisible_characters_does_not_refuse_everything() {
    let g = open();
    if g.admin_add_scrub_term(&admin(), "codename", "\u{200b}\u{200b}")
        .is_ok()
    {
        g.post(&alice(), "r", "an ordinary message").unwrap();
    }
}

#[test]
fn a_whole_word_of_only_lookalike_letters_that_spells_the_term_is_caught() {
    // "pop" typed with Cyrillic er, o, er (#1822): a word of its own script, but it spells the listed term in full
    let g = with_term("pop");
    assert!(refused_as_scrub(&g, "\u{440}\u{43e}\u{440}"));
    assert!(refused_as_scrub(&g, "say \u{420}\u{41e}\u{420}, then go"));
    // Greek omicron and rho
    assert!(refused_as_scrub(&g, "\u{3c1}\u{3bf}\u{3c1}"));
    let g = with_term("Quillfeather Logistics");
    assert!(refused_as_scrub(&g, "x Quillfeather L\u{43e}gistics"));
}

#[test]
fn only_a_whole_word_that_spells_the_term_is_caught_in_a_word_of_lookalikes() {
    let g = with_term("pop");
    // other Cyrillic words, even ones that share letters or contain the letters, are not refused
    g.post(&alice(), "r", "\u{441}\u{43e}\u{43b}").unwrap();
    g.post(
        &alice(),
        "r",
        "\u{440}\u{43e}\u{440}\u{430} \u{43f}\u{43e}\u{43f}",
    )
    .unwrap();
    g.post(&alice(), "r", "\u{43f}\u{440}\u{43e}\u{440}\u{43e}\u{43a}")
        .unwrap();
    // a Cyrillic term is not matched by Latin text that its lookalikes spell
    let g = with_term("\u{43a}\u{43e}\u{442}");
    g.post(&alice(), "r", "kot").unwrap();
}

#[test]
fn case_accents_combining_marks_and_math_letters_are_caught() {
    let g = with_term("Caf\u{e9} Noir");
    for text in [
        "CA\u{200b}F\u{c9} noir",
        "caf\u{e9}\u{300} noir",
        "\u{1d402}af\u{e9} Noir",
        "\u{ff23}\u{ff21}F\u{c9}\u{3000}NOIR",
        "ca\u{fe0f}f\u{e9}\u{e0100} noir",
        "caf\u{e9}\u{e0041} noir",
    ] {
        assert!(refused_as_scrub(&g, text), "{text:?}");
    }
}

#[test]
fn a_word_that_begins_with_a_lookalike_is_caught() {
    let g = with_term("pop");
    assert!(refused_as_scrub(&g, "\u{440}op"));
    assert!(refused_as_scrub(&g, "\u{ff30}\u{ff2f}\u{ff30}"));
    assert!(refused_as_scrub(&g, "\u{ff50}\u{ff4f}\u{ff50}\u{ff0e}"));
}

#[test]
fn a_term_with_a_symbol_or_a_space_written_backwards_is_refused_as_a_whole_word() {
    // #1821
    let g = with_term("quokka.internal");
    assert!(refused_as_scrub(&g, "lanretni.akkouq"));
    assert!(refused_as_scrub(&g, "host: LANRETNI.AKKOUQ, ok"));
    let g = with_term("Quillfeather Logistics");
    assert!(refused_as_scrub(&g, "scitsigol rehtaeflliuq"));
    assert!(refused_as_scrub(
        &g,
        "see scitsigol\u{200b} rehtaefll\u{456}uq"
    ));
    // not inside a longer word
    g.post(&alice(), "r", "xscitsigol rehtaeflliuqx").unwrap();
}

#[test]
fn a_plain_word_term_is_never_refused_for_its_reverse() {
    // `reward` backwards is `drawer`: the floor leaves a letters-only term to the rules judge, which holds it (#1821)
    let g = with_term("reward");
    g.post(&alice(), "r", "the drawer is stuck").unwrap();
    let g = with_term("stressed");
    g.post(&alice(), "r", "desserts for all").unwrap();
    // short terms with a symbol are not read backwards either
    let g = with_term("a.b-c");
    g.post(&alice(), "r", "c-b.a").unwrap();
}

#[test]
fn a_filler_or_braille_blank_between_words_is_caught() {
    let g = with_term("Caf\u{e9} Noir");
    for sep in ["\u{3164}", "\u{ffa0}", "\u{2800}", "\u{3164}\u{3164}"] {
        assert!(
            refused_as_scrub(&g, &format!("about Caf\u{e9}{sep}Noir")),
            "{sep:?}"
        );
    }
    g.post(&alice(), "r", "Caf\u{e9}\u{3164}Bar").unwrap();
}

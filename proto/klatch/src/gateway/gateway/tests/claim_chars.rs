//! #1798, owner decision B: a claim path or reason may hold ZWNJ, ZWJ, VS16 and the no-break spaces (normal text and
//! emoji), and is still refused with any character that can reorder or hide text. The same rule holds for passive
//! claims. Stored rows keep the raw characters.

use super::*;
use crate::domain::PassiveOutcome;
use crate::domain::claim_chars_corpus::{ACCEPTED, REFUSED, SPOOF};

fn stored(g: &Gateway<SpyStore>) -> Vec<(String, String)> {
    g.claims(&bob(), "lobby")
        .unwrap()
        .into_iter()
        .map(|c| (c.path, c.reason))
        .collect()
}

#[test]
fn a_path_and_reason_with_zwnj_zwj_vs16_or_a_no_break_space_are_claimed_and_stored_raw() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    for (path, c) in ACCEPTED {
        let reason = format!("why{c}");
        g.claim(&alice(), "lobby", &ClaimSpec::new(path, 600, &reason))
            .unwrap_or_else(|e| panic!("{path:?}: {e}"));
        assert!(
            stored(&g).contains(&(path.to_string(), reason.clone())),
            "{path:?}"
        );
    }
}

#[test]
fn a_path_with_a_character_that_can_reorder_or_hide_text_is_refused_without_echoing_it() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    for &c in REFUSED {
        let path = format!("src/a{c}txt.exe");
        let e = g
            .claim(&alice(), "lobby", &ClaimSpec::new(&path, 600, ""))
            .unwrap_err()
            .to_string();
        assert!(e.contains("bad claim path"), "{c:?}: {e}");
        assert!(!e.contains(c), "the refusal repeats the text: {e:?}");
    }
    let e = g
        .claim(&alice(), "lobby", &ClaimSpec::new(SPOOF, 600, ""))
        .unwrap_err();
    assert!(e.to_string().contains("bad claim path"), "{e}");
    assert!(stored(&g).is_empty());
}

#[test]
fn a_reason_with_a_character_that_can_reorder_or_hide_text_is_refused() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    for &c in REFUSED {
        let reason = format!("done{c}gnp.exe");
        let e = g
            .claim(&alice(), "lobby", &ClaimSpec::new("src/a.rs", 600, &reason))
            .unwrap_err()
            .to_string();
        assert!(e.contains("bad claim reason"), "{c:?}: {e}");
    }
    assert!(stored(&g).is_empty());
}

#[test]
fn a_passive_claim_takes_the_accepted_paths_and_skips_the_refused_ones() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    for (path, _) in ACCEPTED {
        assert_eq!(crate::domain::passive_path(path).as_deref(), Some(path));
        assert_eq!(
            g.passive_claim(&alice(), path).unwrap(),
            PassiveOutcome::Granted,
            "{path:?}"
        );
    }
    let taken = stored(&g).len();
    assert_eq!(taken, ACCEPTED.len());
    for &c in REFUSED {
        let path = format!("src/a{c}txt.exe");
        assert_eq!(crate::domain::passive_path(&path), None, "{c:?}");
        assert_eq!(
            g.passive_claim(&alice(), &path).unwrap(),
            PassiveOutcome::Skipped,
            "{c:?}"
        );
    }
    assert_eq!(crate::domain::passive_path(SPOOF), None);
    assert_eq!(stored(&g).len(), taken);
}

/// #1872 item 1 (owner decision c): a reserved scope name takes none of the invisible characters.
#[test]
fn a_reserved_scope_name_with_an_invisible_character_is_refused_before_it_can_look_alike() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    for p in [
        "merge:main\u{200c}",
        "ticket:602\u{200c}",
        "tick\u{200d}et:602",
        "pr:7\u{202f}",
        "ask:\u{fe0f}5",
        "design-item:66\u{a0}",
    ] {
        for shared in [false, true] {
            let mut spec = ClaimSpec::new(p, 600, "");
            spec.shared = shared;
            let e = g.claim(&alice(), "lobby", &spec).unwrap_err().to_string();
            assert!(e.contains("invisible"), "{p:?}: {e}");
            assert!(!e.contains('\u{200c}') && !e.contains('\u{202f}'), "{e:?}");
        }
    }
    assert!(stored(&g).is_empty());
    // the plain names and ordinary paths with the characters are unchanged
    g.claim(&alice(), "lobby", &ClaimSpec::new("ticket:602", 600, ""))
        .unwrap();
    g.claim(
        &alice(),
        "lobby",
        &ClaimSpec::new("src/a\u{200c}.rs", 600, ""),
    )
    .unwrap();
}

#[test]
fn a_lookalike_of_a_held_path_conflicts_with_it() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.claim(&alice(), "lobby", &ClaimSpec::new("src/a.rs", 600, ""))
        .unwrap();
    for c in ['\u{200c}', '\u{200d}', '\u{fe0f}', '\u{a0}', '\u{202f}'] {
        let p = format!("src/a{c}.rs");
        assert!(
            g.claim(&bob(), "lobby", &ClaimSpec::new(&p, 600, ""))
                .is_err(),
            "{c:?}"
        );
    }
    let p = "sr\u{200d}c/a.rs";
    assert!(
        g.claim(&bob(), "lobby", &ClaimSpec::new(p, 600, ""))
            .is_err()
    );
    assert_eq!(stored(&g).len(), 1);
}

/// A key stored with an invisible character keeps its raw form and still blocks the plain path (no migration).
#[test]
fn a_raw_key_stored_with_an_invisible_character_still_blocks_the_plain_path() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.claim(
        &alice(),
        "lobby",
        &ClaimSpec::new("notes/a\u{200c}b.md", 600, ""),
    )
    .unwrap();
    assert_eq!(stored(&g)[0].0, "notes/a\u{200c}b.md");
    assert!(
        g.claim(&bob(), "lobby", &ClaimSpec::new("notes/ab.md", 600, ""))
            .is_err()
    );
}

/// #1872 item 2: `src/a.rs   ` looks the same as `src/a.rs`, so a leading or trailing space is refused.
#[test]
fn a_leading_or_trailing_space_in_a_claim_path_is_refused_with_a_clear_message() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    for p in [
        "src/a.rs   ",
        " src/a.rs",
        "src/a.rs\u{a0}",
        "src/a.rs\u{3000}",
    ] {
        let e = g
            .claim(&alice(), "lobby", &ClaimSpec::new(p, 600, ""))
            .unwrap_err()
            .to_string();
        assert!(e.contains("leading or trailing space"), "{p:?}: {e}");
    }
    assert!(stored(&g).is_empty());
    // a work item name is still trimmed to one form (#632)
    g.claim(
        &alice(),
        "lobby",
        &ClaimSpec::new("Design-Item:66 ", 600, ""),
    )
    .unwrap();
    assert_eq!(stored(&g)[0].0, "design-item:66");
    // a passive claim skips such a path
    assert_eq!(crate::domain::passive_path("src/a.rs "), None);
    assert_eq!(crate::domain::passive_path(" src/a.rs"), None);
}

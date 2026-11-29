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

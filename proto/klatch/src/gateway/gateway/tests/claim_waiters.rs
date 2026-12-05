//! Who waits on a live claim (#1725): a refused claim is a wait, and the guarded read lists each wait with the
//! holder it waits on. Names, paths and seconds only; no reason, no text.

use super::*;

fn carol() -> Principal {
    Principal::unattributed("carol")
}

#[test]
fn a_refused_claim_is_listed_as_a_wait_on_the_holder_and_ages() {
    let (g, t) = timed();
    g.claim(
        &alice(),
        "r",
        &ClaimSpec::new("src/a.rs", 500, "SECRET-REASON"),
    )
    .unwrap();
    assert!(g.claim_waiters(&carol(), "r").unwrap().is_empty());
    assert!(
        g.claim(&bob(), "r", &ClaimSpec::new("src/a.rs", 100, ""))
            .is_err()
    );
    t.set(t.get() + 30);
    let w = g.claim_waiters(&carol(), "r").unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!(
        (
            w[0].member.as_str(),
            w[0].path.as_str(),
            w[0].holder.as_str()
        ),
        ("bob", "src/a.rs", "alice")
    );
    assert_eq!((w[0].claim.as_str(), w[0].waiting_secs), ("src/a.rs", 30));
}

#[test]
fn an_overlapping_path_names_the_claim_that_blocks() {
    let (g, _) = timed();
    g.claim(&alice(), "r", &ClaimSpec::new("src", 500, ""))
        .unwrap();
    assert!(
        g.claim(&bob(), "r", &ClaimSpec::new("src/a.rs", 100, ""))
            .is_err()
    );
    let w = g.claim_waiters(&carol(), "r").unwrap();
    assert_eq!(
        (w[0].path.as_str(), w[0].claim.as_str()),
        ("src/a.rs", "src")
    );
}

#[test]
fn a_wait_ends_with_the_release_and_with_the_window() {
    let (g, t) = timed();
    g.claim(&alice(), "r", &ClaimSpec::new("p", 500, ""))
        .unwrap();
    assert!(g.claim(&bob(), "r", &ClaimSpec::new("p", 100, "")).is_err());
    g.release(&alice(), "r", "p").unwrap();
    assert!(
        g.claim_waiters(&carol(), "r").unwrap().is_empty(),
        "released"
    );
    g.claim(&alice(), "r", &ClaimSpec::new("p", 5_000, ""))
        .unwrap();
    assert!(g.claim(&bob(), "r", &ClaimSpec::new("p", 100, "")).is_err());
    t.set(t.get() + 121);
    assert!(
        g.claim_waiters(&carol(), "r").unwrap().is_empty(),
        "past the wait window"
    );
}

#[test]
fn the_read_is_guarded_like_claims() {
    let (g, _) = timed();
    assert!(g.claim_waiters(&alice(), "r").is_ok());
    assert!(is_invalid(g.claim_waiters(&alice(), "bad room!")));
}

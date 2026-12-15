//! A flood of bad credentials must not become a flood of store writes (#2858, R9): each minute keeps a bounded number
//! of credential refusal rows, the rest are counted in memory and shown by one audit row when the minute is over.

use super::super::workers::CREDENTIAL_REFUSAL_ROWS_PER_MINUTE as CAP;
use super::*;

fn bad(g: &Gateway<SpyStore>, n: usize) {
    let token = crate::keys::Token::generate().unwrap();
    for i in 0..n {
        let e = g.verify_credential(&format!("w-{i}"), &token).unwrap_err();
        assert_eq!(rule_of(e), "credential");
    }
}

fn rows(g: &Gateway<SpyStore>) -> usize {
    g.store_for_tests()
        .refusals(10_000)
        .unwrap()
        .iter()
        .filter(|r| r.rule == "credential")
        .count()
}

fn summaries(g: &Gateway<SpyStore>) -> Vec<String> {
    g.store_for_tests()
        .audit_log(1000)
        .unwrap()
        .into_iter()
        .filter(|a| a.action == "credential-refusals-throttled")
        .map(|a| a.detail)
        .collect()
}

#[test]
fn a_minute_keeps_a_bounded_number_of_credential_refusal_rows() {
    let (g, _t) = timed();
    bad(&g, CAP as usize + 40);
    assert_eq!(rows(&g), CAP as usize);
}

#[test]
fn the_next_minute_keeps_rows_again_and_one_row_counts_what_was_left_out() {
    let (g, t) = timed();
    bad(&g, CAP as usize + 40);
    assert!(
        summaries(&g).is_empty(),
        "nothing is written for a minute that is not over"
    );
    t.set(t.get() + 60);
    bad(&g, 1);
    assert_eq!(rows(&g), CAP as usize + 1);
    assert_eq!(summaries(&g), ["40 credential refusals not recorded"]);
}

#[test]
fn a_good_credential_still_proves_in_a_flood() {
    let (g, _t) = timed();
    let token = g
        .admin_issue_credential(
            &admin(),
            &CredentialSpec {
                member: "w-1",
                clearance: "internal",
                ttl: 600,
                max_life: None,
                parent: None,
            },
        )
        .unwrap();
    bad(&g, CAP as usize + 5);
    assert!(g.verify_credential("w-1", &token).is_ok());
}

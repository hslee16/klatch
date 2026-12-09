//! A full refusal window does not blind the circuit breaker (#2343): the global row bound of #2255 drops rows, and the
//! breaker must still stop a member after its safety refusals.

use super::*;

/// More refusals than one window keeps (`MAX_REFUSAL_ROWS`, 1000), of a rule the breaker ignores.
fn fill_the_window(g: &Gateway<SpyStore>) {
    g.admin_close_room(&admin(), "shut", true).unwrap();
    for _ in 0..1_000 {
        assert_eq!(
            rule_of(g.post(&alice(), "shut", "again").unwrap_err()),
            "admin-close"
        );
    }
}

#[test]
fn five_safety_refusals_stop_a_member_while_the_refusal_window_is_full() {
    let g = open();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    fill_the_window(&g);
    for i in 0..5 {
        assert_eq!(
            rule_of(g.post(&bob(), "vault", &format!("probe {i}")).unwrap_err()),
            "clearance"
        );
    }
    assert_eq!(
        rule_of(g.post(&bob(), "town", "anything").unwrap_err()),
        "breaker"
    );
}

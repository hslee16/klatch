//! The `claim_waiters` wire method (#1725): who waits on a live claim, names, paths and seconds only.

use super::*;

fn call(
    g: &Gateway<SqliteStore>,
    who: &Principal,
    params: Value,
) -> (bool, Option<Value>, Option<(String, String)>) {
    response(&run(g, who, &[req("w", "claim_waiters", params)]), "w")
}

fn claim(g: &Gateway<SqliteStore>, who: &Principal, path: &str, reason: &str) -> bool {
    let p = json!({"room":"r","path":path,"reason":reason});
    response(&run(g, who, &[req("c", "claim", p)]), "c").0
}

#[test]
fn a_refused_claim_shows_as_a_waiter_with_the_holder_and_no_reason() {
    let g = gateway();
    assert!(claim(&g, &alice(), "src/a.rs", "SECRET-REASON"));
    assert!(!claim(&g, &bob(), "src/a.rs", "ALSO-SECRET"));
    let (ok, result, err) = call(&g, &alice(), json!({"room":"r"}));
    assert!(ok, "{err:?}");
    let r = result.unwrap();
    assert_eq!(
        r,
        json!({"waiters":[{"member":"bob","path":"src/a.rs","holder":"alice","claim":"src/a.rs","waiting_secs":0}]})
    );
    assert!(!r.to_string().contains("SECRET"));
}

#[test]
fn no_waiter_is_an_empty_list() {
    let g = gateway();
    let (ok, result, _) = call(&g, &alice(), json!({"room":"r"}));
    assert!(ok);
    assert_eq!(result.unwrap(), json!({"waiters":[]}));
}

#[test]
fn a_missing_room_is_invalid() {
    let g = gateway();
    let (ok, _, err) = call(&g, &alice(), json!({}));
    assert!(!ok);
    assert!(err.is_some());
}

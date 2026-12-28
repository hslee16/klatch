//! The `room_stats` wire method (#3058): the room tier of the stats, for a member of the room, over the daemon.

use super::*;

fn call(
    g: &Gateway<SqliteStore>,
    who: &Principal,
    params: Value,
) -> (bool, Option<Value>, Option<(String, String)>) {
    response(&run(g, who, &[req("s", "room_stats", params)]), "s")
}

#[test]
fn a_member_reads_the_counts_and_the_text_over_the_wire() {
    let g = gateway();
    let p = json!({"room":"r","body":"MARKER-3058-wire"});
    assert!(response(&run(&g, &alice(), &[req("p", "post", p)]), "p").0);
    let (ok, result, err) = call(&g, &alice(), json!({"room":"r"}));
    assert!(ok, "{err:?}");
    let r = result.unwrap();
    assert_eq!(r["stats"]["messages"], 1);
    assert!(r["text"].as_str().unwrap().starts_with("room r "), "{r}");
    assert!(!r.to_string().contains("MARKER-3058"), "{r}");
}

#[test]
fn a_non_member_is_refused_over_the_wire() {
    let g = gateway();
    let p = json!({"room":"r","body":"hello"});
    assert!(response(&run(&g, &alice(), &[req("p", "post", p)]), "p").0);
    let (ok, result, err) = call(&g, &bob(), json!({"room":"r"}));
    assert!(!ok, "{result:?}");
    assert_eq!(err.unwrap().0, "refused");
}

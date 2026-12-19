//! #3097: `klatch asks --json` prints one JSON object per open ask, and the text output does not change.
mod common;

use common::*;

fn rows(out: &str) -> Vec<serde_json::Value> {
    out.lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l}: {e}")))
        .collect()
}

#[test]
fn asks_json_has_one_object_per_open_ask() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("a", &["ask", "lobby", "review: PR 12, please read it"]);
    h.ok("a", &["ask", "lobby", "decision: A or B?"]);
    let out = h.ok("b", &["asks", "lobby", "--json"]);
    let v = rows(&out);
    assert_eq!(v.len(), 2, "{out}");
    assert_eq!(v[0]["sender"], "a");
    assert_eq!(v[0]["claimed"], false);
    assert!(v[0]["seq"].as_i64().unwrap() > 0 && v[0]["seconds_ago"].as_i64().unwrap() >= 0);
    assert!(
        v[0]["text"].as_str().unwrap().contains("please read it"),
        "{}",
        v[0]
    );
    assert!(
        v[1]["text"].as_str().unwrap().contains("A or B"),
        "{}",
        v[1]
    );
}

#[test]
fn asks_json_shows_a_claimed_ask_and_drops_a_closed_one() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("a", &["ask", "lobby", "review: first"]);
    h.ok("a", &["ask", "lobby", "review: second"]);
    let first = rows(&h.ok("b", &["asks", "lobby", "--json"]))[0]["seq"]
        .as_i64()
        .unwrap();
    h.ok("b", &["claim", "lobby", &format!("ask:{first}")]);
    let v = rows(&h.ok("b", &["asks", "lobby", "--json"]));
    assert_eq!(
        v.iter().filter(|r| r["claimed"] == true).count(),
        1,
        "{v:?}"
    );
    h.ok("b", &["answer", "lobby", &first.to_string(), "done"]);
    let left = rows(&h.ok("b", &["asks", "lobby", "--json"]));
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn the_text_form_of_asks_is_unchanged() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("a", &["ask", "lobby", "review: PR 12"]);
    let text = h.ok("b", &["asks", "lobby"]);
    assert!(
        text.starts_with('#') && text.contains("unclaimed") && !text.contains('{'),
        "{text}"
    );
}

#[test]
fn asks_json_with_no_open_ask_prints_nothing() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    assert!(h.ok("a", &["asks", "lobby", "--json"]).is_empty());
}

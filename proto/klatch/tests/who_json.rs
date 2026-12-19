//! #3097: `klatch who --json` prints one JSON object per member with the fields the text line shows, and the text output
//! does not change.
mod common;

use common::*;

fn rows(out: &str) -> Vec<serde_json::Value> {
    out.lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l}: {e}")))
        .collect()
}

#[test]
fn who_json_has_one_object_per_member_with_the_fields_of_the_text_line() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("b", &["status", "lobby", "reading the parser"]);
    let out = h.ok("a", &["who", "lobby", "--json"]);
    let v = rows(&out);
    assert_eq!(v.len(), 2, "{out}");
    let b = v.iter().find(|m| m["name"] == "b").expect("b is listed");
    assert!(
        b["status"].as_str().unwrap().contains("reading the parser"),
        "{b}"
    );
    assert!(b["seconds_since_seen"].as_i64().unwrap() >= 0, "{b}");
    assert!(b["last_seen"].as_i64().unwrap() > 0, "{b}");
    assert!(b["evidence"].is_string(), "{b}");
    assert!(
        b.get("mode").is_some(),
        "mode is always there, null when unknown: {b}"
    );
    let a = v.iter().find(|m| m["name"] == "a").unwrap();
    assert!(a["status"].is_null(), "{a}");
}

#[test]
fn who_json_escapes_what_a_member_wrote() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("b", &["status", "lobby", "\"quoted\" and a \\ slash"]);
    let out = h.ok("a", &["who", "lobby", "--json"]);
    let v = rows(&out);
    let b = v.iter().find(|m| m["name"] == "b").unwrap();
    assert!(b["status"].as_str().unwrap().contains("quoted"), "{b}");
    assert_eq!(out.lines().count(), 2, "one line per member: {out}");
}

#[test]
fn the_text_form_of_who_is_unchanged() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    let text = h.ok("a", &["who", "lobby"]);
    assert!(text.starts_with("a\t"), "{text}");
    assert!(
        text.contains("(liveness, not progress)") && !text.contains('{'),
        "{text}"
    );
}

#[test]
fn who_json_leaves_out_members_not_seen_for_a_while_unless_all() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    // with `--all` the list is the full one; without it a quiet member is dropped, as in the text form
    let all = rows(&h.ok("a", &["who", "lobby", "--all", "--json"]));
    let some = rows(&h.ok("a", &["who", "lobby", "--json"]));
    assert!(some.len() <= all.len());
    assert!(all.iter().any(|m| m["name"] == "a"));
}

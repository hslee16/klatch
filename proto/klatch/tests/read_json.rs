//! #3097: `klatch read --json` prints one JSON object per unread message, marks what it showed read, and the text
//! output does not change.
mod common;

use common::*;

fn rows(out: &str) -> Vec<serde_json::Value> {
    out.lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l}: {e}")))
        .collect()
}

fn seeded() -> Home {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("a", &["post", "lobby", "first message"]);
    h.ok("a", &["post", "lobby", "second \"quoted\" message"]);
    h
}

#[test]
fn read_json_has_one_object_per_unread_message() {
    let h = seeded();
    let out = h.ok("b", &["read", "lobby", "--json"]);
    let v = rows(&out);
    assert_eq!(v.len(), 2, "{out}");
    assert_eq!(v[0]["sender"], "a");
    assert!(v[0]["text"].as_str().unwrap().contains("first message"));
    assert!(v[1]["text"].as_str().unwrap().contains("quoted"));
}

#[test]
fn read_json_advances_the_cursor_and_peek_does_not() {
    let h = seeded();
    let peeked = rows(&h.ok("b", &["read", "lobby", "--peek", "--json"]));
    assert_eq!(peeked.len(), 2);
    assert_eq!(
        rows(&h.ok("b", &["read", "lobby", "--peek", "--json"])).len(),
        2
    );
    assert_eq!(rows(&h.ok("b", &["read", "lobby", "--json"])).len(), 2);
    let again = h.ok("b", &["read", "lobby", "--json"]);
    assert!(rows(&again).is_empty(), "{again}");
}

#[test]
fn read_json_prints_nothing_when_nothing_is_unread() {
    let h = seeded();
    h.ok("b", &["read", "lobby"]);
    let out = h.ok("b", &["read", "lobby", "--json"]);
    assert!(out.trim().is_empty(), "{out}");
}

#[test]
fn the_text_form_of_read_is_unchanged() {
    let h = seeded();
    let text = h.ok("b", &["read", "lobby"]);
    assert!(text.starts_with('['), "{text}");
    assert!(!text.contains("\"seq\""), "{text}");
}

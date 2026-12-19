//! #3097: `klatch wait --json` prints one JSON object per message that woke it (with its room), a last
//! `{"timeout":S,"rooms":"..."}` object when nothing came, and moves the cursor like the text form.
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
fn wait_json_has_one_object_per_message_with_its_room() {
    let h = seeded();
    let out = h.ok("b", &["wait", "lobby", "--timeout", "0", "--json"]);
    let v = rows(&out);
    assert_eq!(v.len(), 2, "{out}");
    assert_eq!(v[0]["room"], "lobby");
    assert_eq!(v[0]["sender"], "a");
    assert!(v[1]["text"].as_str().unwrap().contains("quoted"));
}

#[test]
fn wait_json_marks_read_and_peek_does_not() {
    let h = seeded();
    let peeked = h.ok(
        "b",
        &["wait", "lobby", "--timeout", "0", "--peek", "--json"],
    );
    assert_eq!(rows(&peeked).len(), 2);
    assert_eq!(
        h.ok("b", &["read", "lobby", "--peek", "--json"])
            .lines()
            .count(),
        2
    );
    h.ok("b", &["wait", "lobby", "--timeout", "0", "--json"]);
    assert!(
        h.ok("b", &["read", "lobby", "--peek", "--json"])
            .trim()
            .is_empty()
    );
}

#[test]
fn wait_json_says_so_when_it_times_out() {
    let h = seeded();
    h.ok("b", &["read", "lobby"]);
    let out = h.ok("b", &["wait", "lobby", "--timeout", "0", "--json"]);
    let v = rows(&out);
    assert_eq!(v.len(), 1, "{out}");
    assert_eq!(v[0]["timeout"], 0);
    assert_eq!(v[0]["rooms"], "lobby");
}

#[test]
fn the_text_form_of_wait_is_unchanged() {
    let h = seeded();
    let text = h.ok("b", &["wait", "lobby", "--timeout", "0"]);
    assert!(text.contains("[lobby "), "{text}");
    assert!(!text.contains("\"seq\""), "{text}");
}

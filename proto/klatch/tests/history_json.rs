//! #3097: `klatch history --json` prints one JSON object per message, and the text output does not change.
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
    h.ok("b", &["post", "lobby", "second \"quoted\" message"]);
    h.ok("a", &["post", "lobby", "third message"]);
    h
}

#[test]
fn history_json_has_one_object_per_message_in_order() {
    let h = seeded();
    let out = h.ok("b", &["history", "lobby", "--json"]);
    let v = rows(&out);
    assert_eq!(v.len(), 3, "{out}");
    assert_eq!(v[0]["sender"], "a");
    assert!(v[0]["text"].as_str().unwrap().contains("first message"));
    assert!(v[1]["text"].as_str().unwrap().contains("quoted"));
    let seqs: Vec<i64> = v.iter().map(|m| m["seq"].as_i64().unwrap()).collect();
    assert!(seqs.windows(2).all(|w| w[0] < w[1]), "{seqs:?}");
    assert!(v[0]["ts"].as_i64().unwrap() > 0);
}

#[test]
fn history_json_takes_last_and_since_like_the_text_form() {
    let h = seeded();
    let last = rows(&h.ok("b", &["history", "lobby", "--last", "2", "--json"]));
    assert_eq!(last.len(), 2);
    assert!(last[1]["text"].as_str().unwrap().contains("third"));
    let since = last[0]["seq"].as_i64().unwrap();
    let after = rows(&h.ok(
        "b",
        &["history", "lobby", "--since", &since.to_string(), "--json"],
    ));
    assert_eq!(after.len(), 1, "{after:?}");
}

#[test]
fn history_json_moves_no_cursor_and_the_text_form_is_unchanged() {
    let h = seeded();
    let before = h.ok("b", &["read", "lobby", "--peek"]);
    h.ok("b", &["history", "lobby", "--json"]);
    assert_eq!(h.ok("b", &["read", "lobby", "--peek"]), before);
    let text = h.ok("b", &["history", "lobby"]);
    assert!(text.starts_with('['), "{text}");
    assert!(
        text.contains("first message") && !text.contains("\"seq\""),
        "{text}"
    );
}

#[test]
fn history_json_for_a_room_with_no_messages_prints_nothing() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    assert!(h.ok("a", &["history", "lobby", "--json"]).is_empty());
}

#[test]
fn a_forward_json_page_cut_by_bytes_ends_with_the_left_count_and_where_to_resume() {
    let h = seeded();
    for i in 0..20 {
        h.ok(
            "a",
            &["post", "lobby", &format!("{i} {}", "x".repeat(2000))],
        );
    }
    let out = h.ok("b", &["history", "lobby", "--since", "0", "--json"]);
    let v = rows(&out);
    let (note, shown) = v.split_last().unwrap();
    assert!(note["more"].as_u64().unwrap() >= 1, "{note}");
    assert_eq!(note["resume_since"], shown.last().unwrap()["seq"], "{note}");
    assert_eq!(
        shown.len() as u64 + note["more"].as_u64().unwrap(),
        23,
        "{note}"
    );
}

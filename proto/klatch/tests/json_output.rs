//! #3097: machine-readable output for the read commands, so a harness adapter parses fields and not tab separated text.
//! `claims --json` prints one JSON object per line with the fields the text row shows; the text form is unchanged.
mod common;

use common::*;

fn lines_of(json: &str) -> Vec<serde_json::Value> {
    json.lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect()
}

#[test]
fn claims_json_is_one_object_per_claim_with_the_fields_of_the_text_row() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok(
        "a",
        &["claim", "lobby", "src/a.rs", "--reason", "parser fix"],
    );
    h.ok("b", &["claim", "lobby", "ticket:602"]);
    let objects = lines_of(&h.ok("a", &["claims", "lobby", "--json"]));
    assert_eq!(objects.len(), 2, "{objects:?}");
    let a = objects
        .iter()
        .find(|o| o["path"] == "src/a.rs")
        .expect("a claim on src/a.rs");
    assert_eq!(a["owner"], "a");
    assert_eq!(a["reason"], "parser fix");
    assert!(a["expires"].as_i64().unwrap() > 0, "{a}");
    let left = a["seconds_left"].as_i64().unwrap();
    assert!((1..=600).contains(&left), "{a}");
    assert!(a["scope"].is_string(), "{a}");
    assert!(
        objects
            .iter()
            .any(|o| o["path"] == "ticket:602" && o["owner"] == "b")
    );
}

/// #3177: a claim row says how its holder is doing. A holder that just ran something adds nothing to the text row, and
/// the JSON row always carries `holder_seen_s` (seconds) and `holder_ended`.
#[test]
fn a_claim_row_carries_the_holder_and_a_fresh_holder_adds_nothing_to_the_text() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("a", &["claim", "lobby", "src/a.rs", "--reason", "fix"]);
    let o = &lines_of(&h.ok("b", &["claims", "lobby", "--json"]))[0];
    assert!(
        o["holder_seen_s"]
            .as_i64()
            .is_some_and(|s| (0..120).contains(&s)),
        "{o}"
    );
    assert_eq!(o["holder_ended"], false, "{o}");
    let text = h.ok("b", &["claims", "lobby"]);
    assert!(!text.contains("holder"), "{text}");
    let probed = h.ok("b", &["claims", "lobby", "--probe", "--json"]);
    assert_eq!(lines_of(&probed)[0]["holder_ended"], false, "{probed}");
}

#[test]
fn claims_json_for_no_claims_prints_nothing_and_succeeds() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    assert_eq!(h.ok("a", &["claims", "lobby", "--json"]).trim(), "");
}

#[test]
fn the_text_form_of_claims_is_unchanged() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok(
        "a",
        &["claim", "lobby", "src/a.rs", "--reason", "parser fix"],
    );
    let text = h.ok("a", &["claims", "lobby"]);
    let row: Vec<&str> = text.trim_end().split('\t').collect();
    assert_eq!(row[0], "src/a.rs");
    assert_eq!(row[1], "a");
    assert!(row[2].ends_with("s left"), "{text}");
    assert_eq!(row[3], "parser fix");
    assert!(!text.starts_with('{'), "{text}");
}

#[test]
fn quotes_survive_and_text_is_escaped_as_in_the_text_row() {
    // the fields hold the text row's escaped form (`safe_line`: a backslash is written `\u{5c}`, so what another member typed
    // can never pass for markup), and the JSON around them stays valid whatever the text holds
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok(
        "a",
        &[
            "claim",
            "lobby",
            "dir/a\"b\\c.rs",
            "--reason",
            "say \"hi\" \\ there",
        ],
    );
    let objects = lines_of(&h.ok("a", &["claims", "lobby", "--json"]));
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0]["path"], "dir/a\"b\\u{5c}c.rs");
    assert_eq!(objects[0]["reason"], "say \"hi\" \\u{5c} there");
    let text = h.ok("a", &["claims", "lobby"]);
    assert!(text.contains("a\"b\\u{5c}c.rs"), "{text}");
}

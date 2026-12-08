//! Message bodies, ask and offer text, and handoff payloads show bidi and invisible characters as escapes in every
//! terminal view; the stored message stays as it was sent (#1803).
mod common;

use common::*;

const RLO: &str = "\u{202e}";

fn raw_free(text: &str) {
    for c in ['\u{202e}', '\u{200b}', '\u{2066}', '\u{feff}'] {
        assert!(!text.contains(c), "raw U+{:04x} in: {text:?}", c as u32);
    }
}

fn room() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok(
        "alice",
        &["post", "lobby", &format!("msg a{RLO}b\u{200b}c")],
    );
    h
}

#[test]
fn read_and_history_show_a_bidi_override_as_an_escape() {
    let h = room();
    let hist = h.ok("bob", &["history", "lobby"]);
    raw_free(&hist);
    assert!(hist.contains("msg a\\u{202e}b\\u{200b}c"), "{hist:?}");
    h.ok("bob", &["join", "lobby"]);
    let read = h.ok("bob", &["read", "lobby"]);
    raw_free(&read);
    assert!(read.contains("msg a\\u{202e}b\\u{200b}c"), "{read:?}");
}

#[test]
fn a_handoff_payload_shows_escapes() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok(
        "alice",
        &[
            "post",
            "lobby",
            "done",
            "--kind",
            "report",
            "--payload",
            &format!("p{RLO}q"),
        ],
    );
    let hist = h.ok("bob", &["history", "lobby"]);
    raw_free(&hist);
    assert!(hist.contains("p\\u{202e}q"), "{hist:?}");
}

#[test]
fn asks_board_and_find_show_ask_offer_and_answer_text_as_escapes() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok(
        "alice",
        &[
            "post",
            "lobby",
            &format!("seeking: which gateway port{RLO}x"),
        ],
    );
    h.ok(
        "carol",
        &["post", "lobby", &format!("offering: help{RLO}y")],
    );
    let asks = h.ok("bob", &["asks", "lobby"]);
    raw_free(&asks);
    assert!(asks.contains("port\\u{202e}x"), "{asks:?}");
    let board = h.ok("bob", &["board", "lobby"]);
    raw_free(&board);
    assert!(
        board.contains("port\\u{202e}x") && board.contains("help\\u{202e}y"),
        "{board:?}"
    );
    h.ok(
        "bob",
        &["post", "lobby", &format!("answer to #1: 7878{RLO}z")],
    );
    let found = h.ok("bob", &["find", "lobby", "gateway port"]);
    raw_free(&found);
    assert!(
        found.contains("port\\u{202e}x") && found.contains("7878\\u{202e}z"),
        "{found:?}"
    );
}

#[test]
fn ordinary_arabic_japanese_and_emoji_text_prints_unchanged() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    let body = "\u{645}\u{631}\u{62d}\u{628}\u{627} \u{65e5}\u{672c}\u{8a9e}\u{3000}ok \u{1f468}\u{200d}\u{1f469} \u{2764}\u{fe0f}";
    h.ok("alice", &["post", "lobby", body]);
    let hist = h.ok("bob", &["history", "lobby"]);
    assert!(hist.contains(body), "{hist:?}");
}

#[test]
fn claim_paths_show_a_confusable_slash_and_a_mark_stack_as_escapes() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok(
        "alice",
        &[
            "claim",
            "lobby",
            "src\u{2215}evil.rs\u{338}",
            "--reason",
            "r\u{ff0f}s",
        ],
    );
    h.ok("alice", &["claim", "lobby", "e\u{301}\u{302}ok.rs"]);
    h.ok(
        "alice",
        &["claim", "lobby", "z\u{301}\u{302}\u{303}\u{304}.rs"],
    );
    {
        let view = h.ok("bob", &["claims", "lobby"]);
        assert!(view.contains("src\\u{2215}evil.rs\\u{338}"), "{view:?}");
        assert!(
            !view.contains('\u{2215}') && !view.contains('\u{338}'),
            "{view:?}"
        );
        assert!(view.contains("e\u{301}\u{302}ok.rs"), "{view:?}");
        assert!(
            view.contains("z\u{301}\u{302}\\u{303}\\u{304}.rs"),
            "{view:?}"
        );
    }
}

const TAGS: &str = "\u{e0067}\u{e006f}";

/// #2352: `klatch who`, `klatch tasks` and the SessionStart briefing of a later joiner.
#[test]
fn who_tasks_and_the_briefing_show_hidden_characters_as_escapes() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok(
        "alice",
        &["post", "lobby", &format!("working: build{RLO}b{TAGS}")],
    );
    h.ok(
        "alice",
        &["post", "lobby", &format!("seeking: review: it{RLO}a{TAGS}")],
    );
    h.ok("alice", &["status", "lobby", &format!("busy{RLO}s{TAGS}")]);
    let o = hook_as_session(&h, Some("bob"), "s2", &["hook", "--event", "SessionStart"]);
    let views = [
        h.ok("alice", &["who", "lobby"]),
        h.ok("alice", &["tasks", "lobby"]),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    ];
    for (view, want) in views.iter().zip(["busy", "build", "it"]) {
        raw_free(view);
        assert!(!view.contains(TAGS.chars().next().unwrap()), "{view:?}");
        assert!(view.contains(want), "{view:?}");
        assert!(view.contains("u{202e}"), "{view:?}");
    }
}

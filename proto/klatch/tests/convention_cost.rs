//! What a session pays for klatch's text (#3050): the taught texts, the session start and the per-turn hook, by room
//! size. Sizes are printed bytes; `cargo test --test setup -- convention_cost --nocapture` prints the table.

mod common;

use common::*;

/// Byte caps a change has to pass through on purpose. Sizes count the binary's path as `klatch`, so they do not move
/// with the directory a build is in.
const FULL_CAP: usize = 3450;
const COMPACT_CAP: usize = 1150;
const START_CAP: usize = 3350;
const TURN_CAP: usize = 1050;

fn size(printed: &str) -> usize {
    let exe = env!("CARGO_BIN_EXE_klatch");
    // klatch prints a binary under HOME as `~/...`
    let under_home = std::env::var("HOME")
        .ok()
        .and_then(|home| exe.strip_prefix(&home).map(|rest| format!("~{rest}")));
    let printed = under_home.map_or_else(
        || printed.to_string(),
        |short| printed.replace(&short, "klatch"),
    );
    printed.replace(exe, "klatch").len()
}

/// A room of `members` others, one open ask among them.
fn room_of(members: usize) -> Home {
    let h = Home::new();
    for i in 0..members {
        h.ok(&format!("m{i}"), &["join", "lobby"]);
    }
    h.ok("m0", &["ask", "lobby", "review: the first change"]);
    h
}

fn hook(h: &Home, event: &str) -> usize {
    size(&h.ok("worker", &["hook", "--event", event]))
}

#[test]
fn the_brief_and_the_compact_brief_stay_under_their_caps() {
    let h = Home::new();
    let full = size(&h.ok("worker", &["convention", "--name", "worker"]));
    let compact = size(&h.ok("worker", &["convention", "--name", "worker", "--compact"]));
    println!("full brief {full} bytes, compact brief {compact} bytes");
    assert!(full < FULL_CAP, "{full} bytes");
    assert!(compact < COMPACT_CAP, "{compact} bytes");
}

#[test]
fn the_session_start_and_a_turn_stay_under_their_caps_in_a_small_and_a_large_room() {
    println!("members | session start | quiet turn | turn with 10 unread");
    for members in [2, 8, 30] {
        let h = room_of(members);
        let start = hook(&h, "SessionStart");
        hook(&h, "UserPromptSubmit");
        let quiet = hook(&h, "UserPromptSubmit");
        for i in 0..10 {
            h.ok(
                "m1",
                &[
                    "post",
                    "lobby",
                    &format!("checkpoint: step {i} of the work is done"),
                ],
            );
        }
        let busy = hook(&h, "UserPromptSubmit");
        println!("{members:7} | {start:13} | {quiet:10} | {busy}");
        assert!(start < START_CAP, "{members} members: start {start} bytes");
        assert_eq!(quiet, 0, "{members} members: a quiet turn prints nothing");
        assert!(
            busy > 0 && busy < TURN_CAP,
            "{members} members: {busy} bytes"
        );
    }
}

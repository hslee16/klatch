//! #3186: what a hook digest cuts, the command it names must give back. A member who reads only through hooks never
//! moves the read cursor, so `read --peek` starts at the oldest message every time and never reaches a recent one.
mod common;

use common::*;

/// The command between the backticks of the first `klatch ...` note on the line that holds `marker`.
fn named_command(out: &str, marker: &str) -> Vec<String> {
    let line = out
        .split("\\n")
        .flat_map(str::lines)
        .find(|l| l.contains(marker))
        .unwrap_or_else(|| panic!("no line with {marker:?} in {out}"));
    let from = line.find("`klatch ").expect("a command") + "`klatch ".len();
    let len = line[from..].find('`').expect("a closing backtick");
    line[from..from + len]
        .split_whitespace()
        .map(String::from)
        .collect()
}

fn run(h: &Home, name: &str, args: &[String]) -> String {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    h.ok(name, &args)
}

/// A room with more unread messages than one `read` shows.
fn busy_room() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    for i in 0..50 {
        h.ok("bob", &["post", "lobby", &format!("chatter number {i}")]);
    }
    h
}

#[test]
fn the_command_on_a_cut_line_prints_the_whole_message() {
    let h = busy_room();
    let long = format!("{} the-very-end", "word ".repeat(400));
    h.ok("bob", &["post", "lobby", &long]);
    let out = h.ok("alice", &["hook", "--event", "UserPromptSubmit"]);
    assert!(!out.contains("the-very-end"), "the line is cut: {out}");
    let read = run(&h, "alice", &named_command(&out, "more characters"));
    assert!(read.contains("the-very-end"), "{read}");
}

#[test]
fn the_command_on_the_left_out_count_starts_at_the_first_message_left_out() {
    let h = busy_room();
    // the first hook has shown its digest; the read cursor stays where it was, 50 messages back
    h.ok("alice", &["hook", "--event", "UserPromptSubmit"]);
    for i in 0..50 {
        h.ok("bob", &["post", "lobby", &format!("later number {i}")]);
    }
    let out = h.ok("alice", &["hook", "--event", "UserPromptSubmit"]);
    // the newest are shown and the oldest of the batch left out
    assert!(!out.contains("later number 0\\n"), "{out}");
    let read = run(&h, "alice", &named_command(&out, "more messages not shown"));
    assert!(read.contains("later number 0"), "{read}");
}

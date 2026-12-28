//! The pre-finish print (#3059): when a member posts `status done`, or a turn ends under `--stop-warn`, klatch says
//! what it still owes, in at most four lines of numbers: asks and mentions with no reply, parts it holds that are not
//! done and parts that wait on its parts. It never blocks and never prints what anyone wrote.
mod common;

use common::*;

const STOP: &str = r#"{"session_id":"s-w","hook_event_name":"Stop","cwd":"/tmp"}"#;

fn done(h: &Home) -> String {
    let o = h.run("worker", &["status", "lab", "done"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn stop(h: &Home, flag: bool) -> String {
    let mut args = vec!["hook", "--event", "Stop"];
    if flag {
        args.push("--stop-warn");
    }
    let o = hook_with_payload(h, Some("worker"), STOP, &args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// The number of the message in `lab` whose text holds `needle`.
fn seq_of(h: &Home, needle: &str) -> String {
    let out = h.ok("boss", &["history", "lab"]);
    let line = out
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no {needle}: {out}"));
    let at = line.find('[').expect("a message line") + 1;
    let rest = &line[at..];
    rest.split_whitespace()
        .next()
        .expect("the number")
        .to_string()
}

fn lab() -> Home {
    let h = Home::new().with_store();
    h.ok("worker", &["join", "lab"]);
    h.ok("boss", &["join", "lab"]);
    h
}

#[test]
fn done_lists_an_ask_and_a_mention_without_a_reply_by_number_only() {
    let h = lab();
    h.ok("boss", &["ask", "lab", "review: @worker SECRET-ASK"]);
    h.ok("boss", &["post", "lab", "@worker SECRET-MENTION"]);
    let ask = seq_of(&h, "SECRET-ASK");
    let mention = seq_of(&h, "SECRET-MENTION");
    let said = done(&h);
    assert!(
        said.contains(&format!("asks for you with no reply: lab #{ask}")),
        "{said}"
    );
    assert!(
        said.contains(&format!("mentions of you with no reply: lab #{mention}")),
        "{said}"
    );
    assert!(!said.contains("SECRET"), "{said}");
}

#[test]
fn a_reply_ends_it_and_nothing_open_says_nothing() {
    let h = lab();
    assert!(!done(&h).contains("no reply"));
    h.ok("boss", &["ask", "lab", "review: @worker please"]);
    let ask = seq_of(&h, "please");
    h.ok("worker", &["answer", "lab", &ask, "looks fine"]);
    let said = done(&h);
    assert!(!said.contains("no reply"), "{said}");
}

#[test]
fn done_lists_the_parts_held_and_the_parts_waiting_on_them() {
    let h = lab();
    h.ok("boss", &["goal", "lab", "ship it"]);
    let g = seq_of(&h, "ship it");
    h.ok("boss", &["part", "lab", &g, "first piece"]);
    let first = seq_of(&h, "first piece");
    h.ok(
        "boss",
        &["part", "lab", &g, "--after", &first, "second piece"],
    );
    let second = seq_of(&h, "second piece");
    h.ok("worker", &["claim", "lab", &format!("part:{first}")]);
    let said = done(&h);
    assert!(
        said.contains(&format!("parts you hold that are not done: lab #{first}")),
        "{said}"
    );
    assert!(
        said.contains(&format!("parts that wait on yours: lab #{second}")),
        "{said}"
    );
    assert!(
        said.lines().filter(|l| l.contains("lab #")).count() <= 4,
        "{said}"
    );
}

#[test]
fn a_stop_under_stop_warn_tells_the_human_and_never_blocks() {
    let h = lab();
    h.ok("boss", &["ask", "lab", "review: @worker SECRET-ASK"]);
    assert_eq!(stop(&h, false).trim(), "");
    let out = stop(&h, true);
    let v: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|_| panic!("not json: {out}"));
    assert!(v.get("decision").is_none(), "{out}");
    let msg = v["systemMessage"].as_str().unwrap();
    assert!(msg.contains("asks for you with no reply"), "{out}");
    assert!(!msg.contains("SECRET"), "{out}");
}

#[test]
fn a_mention_further_back_than_a_plain_history_shows_is_still_listed() {
    let h = lab();
    h.ok("boss", &["post", "lab", "@worker old request"]);
    for n in 0..30 {
        h.ok("boss", &["post", "lab", &format!("chatter {n}")]);
    }
    let said = done(&h);
    assert!(
        said.contains("mentions of you with no reply: lab #"),
        "{said}"
    );
}

/// `who` with its relative times (`2s ago`, `back in 1h`) blanked, so a second passing between two reads is no change
/// (#3379). Everything else it prints is kept.
fn timeless(who: &str) -> String {
    let (mut out, mut digits) = (String::new(), String::new());
    for c in who.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let time = !digits.is_empty() && "smhd".contains(c);
        out.push_str(if time { "N" } else { &digits });
        out.push(c);
        digits.clear();
    }
    out + &digits
}

#[test]
fn owed_prints_the_lines_alone_and_records_marks_and_ends_nothing() {
    let h = lab();
    h.ok("boss", &["ask", "lab", "review: @worker SECRET-ASK"]);
    let ask = seq_of(&h, "SECRET-ASK");
    h.ok(
        "worker",
        &["post", "lab", "parked: waiting on CI, back by 2h"],
    );
    h.ok("boss", &["post", "lab", "unread-mail-marker"]);
    let parked = h.ok("boss", &["who", "lab"]);
    assert!(parked.contains("waiting on CI"), "{parked}");
    let o = hook_with_payload(
        &h,
        Some("worker"),
        STOP,
        &["hook", "--no-join", "--owed", "--event", "Stop"],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let said = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        said.trim(),
        format!("klatch: asks for you with no reply: lab #{ask}"),
    );
    assert_eq!(timeless(&h.ok("boss", &["who", "lab"])), timeless(&parked));
    let digest = h.ok("worker", &["hook", "--no-join"]);
    assert!(digest.contains("unread-mail-marker"), "{digest}");
}

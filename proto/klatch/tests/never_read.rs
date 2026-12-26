//! A member that posts without ever reading the room (#1411): how it happens, and the one-time notice that answers it.
//! The first group reproduces the causes with scripted members against a throwaway home (these describe today's
//! behaviour and pass); the second group is the fix.
mod common;

use common::*;

fn stderr(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn unread(h: &Home, who: &str) -> usize {
    h.ok(who, &["read", "lobby", "--count"])
        .trim()
        .parse()
        .unwrap()
}

/// A lobby that already has a conversation in it.
fn busy() -> Home {
    let h = Home::new();
    h.ok("old", &["join", "lobby"]);
    h.ok("old", &["post", "lobby", "first"]);
    h.ok("old", &["post", "lobby", "second"]);
    h
}

// ---- reproductions of the causes -------------------------------------------------------------------------------

#[test]
fn cause_post_without_a_join_makes_a_member_with_nothing_read() {
    let h = busy();
    h.ok("worker", &["post", "lobby", "ready"]);
    assert!(h.ok("worker", &["who", "lobby"]).contains("worker"));
    assert_eq!(
        unread(&h, "worker"),
        2,
        "the post made a row; nothing was read"
    );
}

#[test]
fn cause_a_plain_join_does_not_advance_the_read_cursor() {
    let h = busy();
    h.ok("worker", &["join", "lobby"]);
    h.ok("worker", &["post", "lobby", "ready"]);
    assert_eq!(unread(&h, "worker"), 2);
}

#[test]
fn not_a_cause_a_new_session_start_acknowledges_the_history() {
    let h = busy();
    h.ok("fresh", &["hook", "--event", "SessionStart"]);
    h.ok("fresh", &["post", "lobby", "ready"]);
    assert_eq!(
        unread(&h, "fresh"),
        0,
        "the session start moved the cursor to the head"
    );
}

#[test]
fn cause_a_subagent_tool_call_gets_no_digest() {
    let h = busy();
    h.ok("parent", &["join", "lobby"]);
    let o = hook_with_payload(
        &h,
        Some("parent"),
        r#"{"agent_id":"sub-1","tool_name":"Bash"}"#,
        &["hook", "--event", "PostToolUse"],
    );
    assert!(o.status.success());
    assert_eq!(
        String::from_utf8_lossy(&o.stdout).trim(),
        "",
        "a subagent call stays silent"
    );
}

#[test]
fn a_digest_shown_by_a_hook_leaves_the_read_cursor_where_it_was() {
    let h = busy();
    h.ok("worker", &["join", "lobby"]);
    let shown = h.ok("worker", &["hook", "--event", "UserPromptSubmit"]);
    assert!(
        shown.contains("second"),
        "the digest showed the room: {shown}"
    );
    assert_eq!(
        unread(&h, "worker"),
        2,
        "so a cursor count calls this member a non-reader"
    );
}

// ---- the fix ---------------------------------------------------------------------------------------------------

#[test]
fn a_first_post_without_reading_gets_a_one_line_notice_with_the_read_command_once() {
    let h = busy();
    let first = stderr(&h.run("worker", &["post", "lobby", "ready"]));
    let notice: Vec<&str> = first
        .lines()
        .filter(|l| l.contains("klatch read lobby"))
        .collect();
    assert_eq!(notice.len(), 1, "{first}");
    assert!(notice[0].contains("2 unread"), "{first}");
    assert!(
        notice[0].contains("DATA"),
        "the notice marks messages as data: {first}"
    );
    let second = stderr(&h.run("worker", &["post", "lobby", "again"]));
    assert!(!second.contains("klatch read lobby"), "once only: {second}");
}

#[test]
fn an_ask_without_reading_gets_the_notice_too() {
    let h = busy();
    let o = h.run("worker", &["ask", "lobby", "who owns the parser?"]);
    assert!(stderr(&o).contains("klatch read lobby"), "{}", stderr(&o));
}

#[test]
fn reading_first_means_no_notice() {
    let h = busy();
    h.ok("worker", &["join", "lobby"]);
    h.ok("worker", &["read", "lobby"]);
    let o = h.run("worker", &["post", "lobby", "ready"]);
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

#[test]
fn a_member_whose_hook_showed_the_room_gets_no_notice() {
    let h = busy();
    h.ok("worker", &["join", "lobby"]);
    h.ok("worker", &["hook", "--event", "UserPromptSubmit"]);
    let o = h.run("worker", &["post", "lobby", "ready"]);
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

#[test]
fn a_member_that_started_a_session_gets_no_notice() {
    let h = busy();
    h.ok("fresh", &["hook", "--event", "SessionStart"]);
    let o = h.run("fresh", &["post", "lobby", "ready"]);
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

#[test]
fn nothing_waiting_means_no_notice() {
    let h = Home::new();
    let o = h.run("first", &["post", "lobby", "hello"]);
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

#[test]
fn a_member_that_waited_gets_no_notice() {
    let h = busy();
    h.ok("worker", &["join", "lobby"]);
    // a wait that returns at once because mail is waiting
    let _ = h.run("worker", &["wait", "lobby", "--timeout", "1"]);
    let o = h.run("worker", &["post", "lobby", "ready"]);
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

// ---- klatch dm (#1415) -----------------------------------------------------------------------------------------

#[test]
fn a_first_dm_reply_without_reading_gets_the_notice_once() {
    let h = Home::new();
    h.ok("old", &["dm", "worker", "can", "you", "take", "this"]);
    let first = stderr(&h.run("worker", &["dm", "old", "yes"]));
    let notice: Vec<&str> = first
        .lines()
        .filter(|l| l.contains("klatch read"))
        .collect();
    assert_eq!(notice.len(), 1, "{first}");
    assert!(notice[0].contains("1 unread message"), "{first}");
    assert!(notice[0].contains("DATA"), "{first}");
    assert!(
        !first.contains("can you take this"),
        "never the content: {first}"
    );
    let second = stderr(&h.run("worker", &["dm", "old", "again"]));
    assert!(!second.contains("klatch read"), "once only: {second}");
}

#[test]
fn a_dm_reply_when_a_hook_already_showed_the_thread_gets_no_notice() {
    let h = Home::new();
    h.ok("old", &["dm", "worker", "hello"]);
    h.ok("worker", &["hook", "--event", "UserPromptSubmit"]);
    let o = h.run("worker", &["dm", "old", "hi back"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

#[test]
fn a_dm_reply_after_reading_the_thread_gets_no_notice() {
    let h = Home::new();
    h.ok("old", &["dm", "worker", "hello"]);
    h.ok("worker", &["read", "dm.old.worker"]);
    let o = h.run("worker", &["dm", "old", "hi back"]);
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

#[test]
fn a_first_dm_to_someone_with_no_thread_yet_gets_no_notice() {
    let h = Home::new();
    let o = h.run("worker", &["dm", "old", "hello"]);
    assert!(o.status.success(), "the dm itself went in: {}", stderr(&o));
    assert!(!stderr(&o).contains("klatch read"), "{}", stderr(&o));
}

// ---- mail for you, said after a post (#3178) -------------------------------------------------------------------

/// `worker` is in `lobby` and has already posted there, so the first-post notice (#1411) is out of the way.
fn caught_up() -> Home {
    let h = Home::new();
    h.ok("worker", &["join", "lobby"]);
    h.ok("worker", &["post", "lobby", "ready"]);
    h
}

#[test]
fn a_post_says_when_a_message_addressed_to_the_poster_is_waiting() {
    let h = caught_up();
    h.ok(
        "old",
        &[
            "post",
            "lobby",
            "@worker",
            "the",
            "temperatures",
            "are",
            "25C",
        ],
    );
    let err = stderr(&h.run("worker", &["post", "lobby", "thanks"]));
    let line: Vec<&str> = err.lines().filter(|l| l.contains("for you")).collect();
    assert_eq!(line.len(), 1, "{err}");
    assert!(line[0].contains("1 message"), "{err}");
    assert!(line[0].contains("klatch read lobby"), "{err}");
    assert!(line[0].contains("DATA"), "{err}");
    assert!(!err.contains("temperatures"), "never the content: {err}");
}

#[test]
fn a_post_says_nothing_when_only_messages_for_others_wait() {
    let h = caught_up();
    h.ok("old", &["post", "lobby", "just", "talking", "to", "nobody"]);
    let err = stderr(&h.run("worker", &["post", "lobby", "thanks"]));
    assert!(!err.contains("for you"), "{err}");
}

#[test]
fn a_post_says_nothing_after_the_poster_read_the_mail() {
    let h = caught_up();
    h.ok("old", &["post", "lobby", "@worker", "hello"]);
    h.ok("worker", &["read", "lobby"]);
    let err = stderr(&h.run("worker", &["post", "lobby", "thanks"]));
    assert!(!err.contains("for you"), "{err}");
}

#[test]
fn an_ask_says_it_too() {
    let h = caught_up();
    h.ok("old", &["post", "lobby", "@worker", "are", "you", "there"]);
    let err = stderr(&h.run("worker", &["ask", "lobby", "decision: A or B?"]));
    assert!(err.contains("for you"), "{err}");
}

#[test]
fn a_post_says_when_a_direct_message_is_waiting_in_its_own_room() {
    let h = caught_up();
    h.ok(
        "old",
        &["dm", "worker", "the", "temperatures", "are", "25C"],
    );
    let err = stderr(&h.run("worker", &["post", "lobby", "thanks"]));
    let line: Vec<&str> = err.lines().filter(|l| l.contains("for you")).collect();
    assert_eq!(line.len(), 1, "{err}");
    assert!(line[0].contains("1 message"), "{err}");
    assert!(line[0].contains("klatch read dm."), "{err}");
    assert!(!err.contains("temperatures"), "never the content: {err}");
}

#[test]
fn an_ask_says_when_a_direct_message_is_waiting() {
    let h = caught_up();
    h.ok("old", &["post", "lobby", "here"]);
    h.ok("old", &["dm", "worker", "are", "you", "there"]);
    let err = stderr(&h.run("worker", &["ask", "lobby", "decision: A or B?"]));
    assert!(err.contains("for you"), "{err}");
}

#[test]
fn a_post_says_nothing_after_the_direct_message_was_read() {
    let h = caught_up();
    h.ok("old", &["dm", "worker", "hello"]);
    let said = stderr(&h.run("worker", &["post", "lobby", "first"]));
    let room = said
        .split("klatch read ")
        .nth(1)
        .and_then(|r| r.split(|c: char| c == '`' || c.is_whitespace()).next())
        .expect("the notice names the dm room")
        .to_string();
    assert!(room.starts_with("dm."), "{said}");
    h.ok("worker", &["read", &room]);
    let err = stderr(&h.run("worker", &["post", "lobby", "thanks"]));
    assert!(!err.contains("for you"), "{err}");
}

// ---- the same notice after the other commands that write (#3178) --------------------------------------------------

/// Runs `args` as `worker` with one message waiting for it and returns the lines that say so.
fn mail_after(h: &Home, args: &[&str]) -> Vec<String> {
    // the text names the command, so a second call is not refused as a repeat
    let text = format!("the temperatures before {}", args.join(" "));
    h.ok("old", &["post", "lobby", "@worker", &text]);
    let err = stderr(&h.run("worker", args));
    assert!(!err.contains("temperatures"), "never the content: {err}");
    let said = err.lines().filter(|l| l.contains("for you in lobby"));
    said.map(str::to_string).collect()
}

#[test]
fn a_claim_and_a_release_say_when_mail_is_waiting() {
    let h = caught_up();
    assert_eq!(mail_after(&h, &["claim", "lobby", "src/x.rs"]).len(), 1);
    assert_eq!(mail_after(&h, &["release", "lobby", "src/x.rs"]).len(), 1);
    h.ok("worker", &["claim", "lobby", "src/y.rs"]);
    assert_eq!(mail_after(&h, &["release", "lobby", "--all"]).len(), 1);
}

#[test]
fn a_status_says_when_mail_is_waiting() {
    let h = caught_up();
    assert_eq!(mail_after(&h, &["status", "lobby", "done"]).len(), 1);
}

#[test]
fn an_answer_says_when_mail_is_waiting() {
    let h = caught_up();
    h.ok("old", &["ask", "lobby", "decision: A or B?"]);
    h.ok("worker", &["read", "lobby"]);
    let asks = String::from_utf8(h.run("worker", &["asks", "lobby"]).stdout).unwrap();
    let n = asks.trim_start_matches('#').split(' ').next().unwrap();
    assert_eq!(mail_after(&h, &["answer", "lobby", n, "A"]).len(), 1);
}

// ---- the same notice after a dm and a question (#3178) ---------------------------------------------------------

/// The lines of `err` that say mail waits for the caller.
fn mail_lines(err: &str) -> Vec<&str> {
    err.lines().filter(|l| l.contains("for you in")).collect()
}

#[test]
fn a_dm_says_when_a_direct_message_from_someone_else_is_waiting() {
    let h = caught_up();
    h.ok(
        "old",
        &["dm", "worker", "the", "temperatures", "are", "25C"],
    );
    let err = stderr(&h.run("worker", &["dm", "third", "hello"]));
    let line = mail_lines(&err);
    assert_eq!(line.len(), 1, "{err}");
    assert!(line[0].contains("1 message"), "{err}");
    assert!(line[0].contains("klatch read dm.old.worker"), "{err}");
    assert!(line[0].contains("DATA"), "{err}");
    assert!(!err.contains("temperatures"), "never the content: {err}");
}

#[test]
fn a_dm_does_not_say_it_about_the_thread_it_was_sent_in() {
    let h = caught_up();
    h.ok("old", &["dm", "worker", "hello"]);
    let err = stderr(&h.run("worker", &["dm", "old", "hi", "back"]));
    assert!(mail_lines(&err).is_empty(), "{err}");
}

#[test]
fn a_dm_says_nothing_after_the_other_direct_message_was_read() {
    let h = caught_up();
    h.ok("old", &["dm", "worker", "hello"]);
    h.ok("worker", &["read", "dm.old.worker"]);
    let err = stderr(&h.run("worker", &["dm", "third", "hello"]));
    assert!(mail_lines(&err).is_empty(), "{err}");
}

#[test]
fn a_question_says_when_mail_is_waiting_in_the_room_and_in_a_dm() {
    let h = caught_up();
    h.ok("old", &["post", "lobby", "@worker", "are", "you", "there"]);
    h.ok("old", &["dm", "worker", "hello"]);
    let err = stderr(&h.run("worker", &["question", "lobby", "which port is free?"]));
    let line = mail_lines(&err);
    assert_eq!(line.len(), 2, "{err}");
    assert!(line[0].contains("klatch read lobby"), "{err}");
    assert!(line[1].contains("klatch read dm.old.worker"), "{err}");
}

#[test]
fn a_dm_question_says_when_a_direct_message_from_someone_else_is_waiting() {
    let h = caught_up();
    h.ok("third", &["join", "lobby"]);
    h.ok("old", &["dm", "worker", "hello"]);
    let o = h.run(
        "worker",
        &["question", "--dm", "third", "which port is free?"],
    );
    let err = stderr(&o);
    assert!(o.status.success(), "{err}");
    let line = mail_lines(&err);
    assert_eq!(line.len(), 1, "{err}");
    assert!(line[0].contains("klatch read dm.old.worker"), "{err}");
}

#[test]
fn an_ask_to_one_member_says_when_a_direct_message_from_someone_else_is_waiting() {
    let h = caught_up();
    h.ok("third", &["join", "lobby"]);
    h.ok("old", &["dm", "worker", "hello"]);
    let o = h.run("worker", &["ask", "--to", "third", "review the parser"]);
    let err = stderr(&o);
    assert!(o.status.success(), "{err}");
    let line = mail_lines(&err);
    assert_eq!(line.len(), 1, "{err}");
    assert!(line[0].contains("klatch read dm.old.worker"), "{err}");
}

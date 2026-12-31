//! Names a person gives at launch (#3453): `claude --name` beats the typed name of the settings, and a session with no
//! typed name takes the repository's directory name. Only for the sessions that are numbered (#3453, #3492).
mod common;

use common::*;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

/// A repository directory called `shop` under the fake home.
fn repo(h: &Home) -> PathBuf {
    let dir = h.0.join("src/shop");
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("web")).unwrap();
    dir
}

fn record(h: &Home, pid: u32, session: &str, entrypoint: &str, name: &str, source: &str) {
    let dir = h.0.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let cwd = repo(h).join("web");
    let text = format!(
        r#"{{"pid":{pid},"sessionId":"{session}","cwd":"{}","procStart":"1","pidDomain":"none","kind":"interactive","entrypoint":"{entrypoint}","name":"{name}","nameSource":"{source}"}}"#,
        cwd.display()
    );
    std::fs::write(dir.join(format!("{pid}.json")), text).unwrap();
}

/// A hook of `sid`, with discovery on and `typed` as `KLATCH_NAME` when there is one.
fn hook(h: &Home, typed: Option<&str>, sid: &str, event: &str) -> Output {
    let input =
        format!(r#"{{"session_id":"{sid}","hook_event_name":"{event}","source":"startup"}}"#);
    let args = ["--discover", "hook", "--event", event];
    let mut c = h.command_at("unused", &args, &h.0, &h.0);
    named(&mut c, typed);
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn named(c: &mut Command, typed: Option<&str>) {
    match typed {
        Some(n) => c.env("KLATCH_NAME", n),
        None => c.env_remove("KLATCH_NAME"),
    };
    c.env_remove("KLATCH_SEAT");
}

/// The members that hold a seat or have been seen, as `who` lists them.
fn members(h: &Home) -> Vec<String> {
    h.ok("reader", &["who", "lobby", "--all"])
        .lines()
        .filter_map(|l| l.split('\t').next())
        .map(str::to_string)
        .filter(|m| m != "reader" && m != "store-setup")
        .collect()
}

fn post(h: &Home, typed: &str, sid: &str, text: &str) -> String {
    let mut c = h.command_at(typed, &["--discover", "post", "lobby", text], &h.0, &h.0);
    let o = c.env("CLAUDE_CODE_SESSION_ID", sid).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let history = h.ok("reader", &["history", "lobby"]);
    let line = history.lines().find(|l| l.contains(text)).unwrap();
    line.split_whitespace().nth(2).unwrap().to_string()
}

#[test]
fn a_name_typed_with_the_harness_beats_the_one_in_the_settings() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "review", "user");
    hook(&h, Some("front"), "sess-a", "SessionStart");
    assert_eq!(post(&h, "front", "sess-a", "as launched"), "review");
    // a later rename does not make a new member
    record(&h, 900_001, "sess-a", "cli", "other", "user");
    hook(&h, Some("front"), "sess-a", "UserPromptSubmit");
    assert_eq!(post(&h, "front", "sess-a", "after a rename"), "review");
    // a name typed on the one command, as a subagent is told to, is still that name
    assert_eq!(post(&h, "task-1", "sess-a", "from a helper"), "task-1");
}

#[test]
fn a_generated_or_unusable_name_is_not_taken() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "shop-3c", "auto");
    record(&h, 900_002, "sess-b", "cli", "fix login bug", "user");
    hook(&h, Some("front"), "sess-a", "SessionStart");
    hook(&h, Some("front"), "sess-b", "SessionStart");
    assert_eq!(post(&h, "front", "sess-a", "one"), "front");
    assert_eq!(post(&h, "front", "sess-b", "two"), "front-2");
}

#[test]
fn with_no_typed_name_an_interactive_session_takes_the_repository_name() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "shop-3c", "auto");
    record(&h, 900_002, "sess-b", "cli", "shop-9f", "derived");
    hook(&h, None, "sess-a", "SessionStart");
    hook(&h, None, "sess-b", "SessionStart");
    hook(&h, None, "sess-a", "UserPromptSubmit");
    let got = members(&h);
    assert!(
        got.contains(&"shop".into()) && got.contains(&"shop-2".into()),
        "{got:?}"
    );
    // the end of one frees its name for the next
    hook(&h, None, "sess-a", "SessionEnd");
    record(&h, 900_003, "sess-c", "cli", "shop-11", "auto");
    hook(&h, None, "sess-c", "SessionStart");
    let got = members(&h);
    assert!(
        !got.iter().any(|m| m == "shop-3" || m.starts_with("shop-1")),
        "{got:?}"
    );
}

#[test]
fn with_no_typed_name_other_sessions_keep_the_name_they_had() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-h", "sdk-cli", "helper", "auto");
    hook(&h, None, "sess-h", "SessionStart");
    let got = members(&h);
    assert!(!got.contains(&"shop".into()), "{got:?}");
}

/// A session that asked for no number is not renamed from its launch either.
#[test]
fn with_no_typed_name_a_session_that_opted_out_takes_no_repository_name() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "shop-3c", "auto");
    let args = ["--discover", "hook", "--event", "SessionStart"];
    let mut c = h.command_at("unused", &args, &h.0, &h.0);
    named(&mut c, None);
    let input = r#"{"session_id":"sess-a","hook_event_name":"SessionStart","source":"startup"}"#;
    let mut child = c
        .env("KLATCH_SEAT", "ephemeral")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap();
    let got = members(&h);
    assert!(!got.contains(&"shop".into()), "{got:?}");
}

/// Only a hook or the channel names a session from its launch: a command that names nobody does not.
#[test]
fn a_command_with_no_typed_name_takes_no_repository_name() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "shop-3c", "auto");
    let args = ["--discover", "post", "lobby", "who am I"];
    let mut c = h.command_at("unused", &args, &h.0, &h.0);
    named(&mut c, None);
    c.env("CLAUDE_CODE_SESSION_ID", "sess-a").output().unwrap();
    let got = members(&h);
    assert!(!got.contains(&"shop".into()), "{got:?}");
}

#[test]
fn a_desktop_app_session_with_no_typed_name_takes_the_repository_name() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "claude-desktop", "shop-3c", "auto");
    hook(&h, None, "sess-a", "SessionStart");
    let got = members(&h);
    assert!(got.contains(&"shop".into()), "{got:?}");
}

#[test]
fn a_repository_that_is_the_home_directory_gives_no_name() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "x-3c", "auto");
    std::fs::remove_dir_all(h.0.join("src/shop/.git")).unwrap();
    std::fs::create_dir_all(h.0.join(".git")).unwrap();
    let dir = h.0.file_name().unwrap().to_string_lossy().into_owned();
    hook(&h, None, "sess-a", "SessionStart");
    let got = members(&h);
    assert!(!got.iter().any(|m| dir.starts_with(m.as_str())), "{got:?}");
}

#[test]
fn a_repository_name_another_session_already_uses_is_left_to_it() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-h", "sdk-cli", "shop", "auto");
    hook(&h, None, "sess-h", "SessionStart");
    hook(&h, Some("shop"), "sess-h", "UserPromptSubmit");
    record(&h, 900_002, "sess-a", "cli", "shop-3c", "auto");
    hook(&h, None, "sess-a", "SessionStart");
    let got = members(&h);
    assert!(got.contains(&"shop-2".into()), "{got:?}");
}

/// A session start of `sid` run as a hook with `args` before it and `seat` as `KLATCH_SEAT`.
fn start(h: &Home, args: &[&str], seat: Option<&str>) {
    let input = r#"{"session_id":"sess-a","hook_event_name":"SessionStart","source":"startup"}"#;
    let args = [args, &["hook", "--event", "SessionStart"][..]].concat();
    let mut c = h.command_at("unused", &args, &h.0, &h.0);
    named(&mut c, Some("front"));
    c.env_remove("KLATCH_DISCOVER");
    if let Some(seat) = seat {
        c.env("KLATCH_SEAT", seat);
    }
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    assert!(child.wait_with_output().unwrap().status.success());
}

#[test]
fn an_opted_out_session_keeps_the_typed_name_of_its_settings() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "review", "user");
    start(&h, &["--discover"], Some("ephemeral"));
    assert_eq!(members(&h), ["front"]);
}

#[test]
fn without_discovery_the_launch_name_is_not_read() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli", "review", "user");
    start(&h, &[], None);
    assert_eq!(members(&h), ["front"]);
}

/// A program that drives the SDK may give its session a name of its own: a set `KLATCH_NAME` wins over it and over
/// the directory name, and with none set the directory names the session, not the program.
#[test]
fn an_sdk_session_keeps_a_set_name_over_the_one_its_program_gave() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "sdk-ts", "made-up", "user");
    hook(&h, Some("front"), "sess-a", "SessionStart");
    assert_eq!(post(&h, "front", "sess-a", "as set"), "front");
    record(&h, 900_002, "sess-b", "sdk-py", "other-made-up", "user");
    hook(&h, None, "sess-b", "SessionStart");
    let got = members(&h);
    assert!(got.contains(&"shop".into()), "{got:?}");
    assert!(!got.iter().any(|m| m.contains("made-up")), "{got:?}");
}

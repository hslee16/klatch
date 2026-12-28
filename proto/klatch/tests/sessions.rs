//! `klatch sessions` (#131): the live coding-agent sessions on this machine, from the harness registry
//! (`~/.claude/sessions/<pid>.json`), judged live the way the rest of klatch judges it. Read only; never a key file.
mod common;

use common::*;
use std::path::Path;
use std::process::{Command, Stdio};

fn sessions(setup: &Setup, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .env("HOME", setup.home())
        .arg("sessions")
        .args(args)
        .output()
        .unwrap()
}

fn registry(setup: &Setup) -> std::path::PathBuf {
    let dir = setup.home().join(".claude").join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn domain() -> &'static str {
    // this machine's own pid domain: `darwin`, or `linux::pid:[<namespace>]` on Linux (#171)
    klatch::harness::this_pid_domain()
}

fn record(pid: u32, start: &str, name: &str) -> String {
    format!(
        r#"{{"pid":{pid},"sessionId":"sess-{pid}","cwd":"/work/project","name":"{name}","procStart":"{start}","pidDomain":"{}"}}"#,
        domain()
    )
}

#[test]
fn no_registry_is_no_sessions_and_not_an_error() {
    let s = Setup::new();
    let o = sessions(&s, &[]);
    assert!(o.status.success());
    assert_eq!(out(&o), "");
    assert!(String::from_utf8_lossy(&o.stderr).contains("no live sessions"));
}

#[test]
fn a_dead_record_and_a_malformed_one_are_ignored_and_counted_and_all_says_why() {
    let s = Setup::new();
    let dir = registry(&s);
    // a pid that no process has, and a record that does not parse
    std::fs::write(
        dir.join("4194000.json"),
        record(4_194_000, "Fri Nov 6 03:04:05 2026", "ghost"),
    )
    .unwrap();
    std::fs::write(dir.join("4194001.json"), "{ not json").unwrap();
    let plain = sessions(&s, &[]);
    assert!(plain.status.success());
    assert_eq!(out(&plain), "");
    let note = String::from_utf8_lossy(&plain.stderr).to_string();
    assert!(
        note.contains("no live sessions") && note.contains("--all"),
        "{note}"
    );
    let all = sessions(&s, &["--all"]);
    let text = out(&all);
    assert!(
        text.contains("ignored\t4194000\tnot running\tghost\t/work/project"),
        "{text}"
    );
    assert!(text.contains("unreadable\t1"), "{text}");
}

#[test]
fn a_key_file_beside_the_records_is_never_read() {
    let s = Setup::new();
    let dir = registry(&s);
    std::fs::write(dir.join("4194002.deadbeef.key"), "TOP-SECRET-TOKEN").unwrap();
    let o = sessions(&s, &["--all"]);
    let everything = out(&o) + &String::from_utf8_lossy(&o.stderr);
    assert!(!everything.contains("TOP-SECRET"), "{everything}");
}

fn wait_until_visible(pid: u32) {
    for _ in 0..100 {
        if !utc_start(pid).is_empty() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("process {pid} never became visible to ps");
}

fn utc_start(pid: u32) -> String {
    let out = Command::new("ps")
        .env("TZ", "UTC")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A real process whose program is called `claude`, so the harness check has something true to find. It is a copy of
/// klatch's own binary (a copied macOS system program such as sleep is killed at launch), serving on a pipe that
/// stays open until the child is killed.
fn fake_claude(dir: &Path) -> std::process::Child {
    let program = dir.join("claude");
    std::fs::copy(env!("CARGO_BIN_EXE_klatch"), &program).unwrap();
    let mut command = Command::new(&program);
    command
        .args(["serve", "--stdio"])
        .env("KLATCH_NAME", "fake")
        .env("KLATCH_HOME", dir.join("fake-home"))
        .env("KLATCH_KEY_DIR", dir.join("fake-keys"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    common::retry_while_busy(|| command.spawn()).unwrap()
}

#[test]
fn a_running_session_is_listed_with_its_directory_and_name_and_a_reused_pid_is_not() {
    let s = Setup::new();
    let dir = registry(&s);
    let mut live = fake_claude(&s.home());
    let pid = live.id();
    wait_until_visible(pid);
    std::fs::write(
        dir.join(format!("{pid}.json")),
        record(pid, &utc_start(pid), "klatch-1"),
    )
    .unwrap();
    let o = sessions(&s, &[]);
    live.kill().unwrap();
    live.wait().unwrap();
    let text = out(&o);
    assert!(o.status.success());
    assert_eq!(
        text.trim(),
        format!("{pid}\tklatch-1\t/work/project\tsess-{pid}"),
        "{text}"
    );

    // the same pid with a start time from another day is a reused pid, not this session
    let mut other = fake_claude(&s.home());
    let pid2 = other.id();
    wait_until_visible(pid2);
    std::fs::write(
        dir.join(format!("{pid2}.json")),
        record(pid2, "Mon Jan 1 00:00:00 2001", "stale"),
    )
    .unwrap();
    let o = sessions(&s, &["--all"]);
    other.kill().unwrap();
    other.wait().unwrap();
    let text = out(&o);
    assert!(
        !text.lines().any(|l| l.starts_with(&pid2.to_string())),
        "listed a reused pid: {text}"
    );
    assert!(
        text.contains(&format!(
            "ignored\t{pid2}\tpid reused by another process\tstale"
        )),
        "{text}"
    );
}

/// A record whose name, cwd and session id hold control characters (built with JSON escapes, so the file is valid).
fn hostile_record(pid: u32, start: &str) -> String {
    format!(
        r#"{{"pid":{pid},"sessionId":"sid\n4242\tadmin","cwd":"/work/p\u0007roj","name":"n\u001b]0;evil\u0007\nx","procStart":"{start}","pidDomain":"{}"}}"#,
        domain()
    )
}

fn no_raw_control_bytes(text: &str) {
    let rows = text.trim_end_matches('\n').lines().count();
    assert!(
        text.bytes()
            .all(|b| b == b'\n' || b == b'\t' || (0x20..0x7f).contains(&b)),
        "{text:?}"
    );
    assert_eq!(rows, 1, "one record is one row: {text:?}");
}

#[test]
fn registry_values_with_control_characters_are_shown_escaped_not_interpreted() {
    let s = Setup::new();
    let dir = registry(&s);
    let mut live = fake_claude(&s.home());
    let pid = live.id();
    wait_until_visible(pid);
    std::fs::write(
        dir.join(format!("{pid}.json")),
        hostile_record(pid, &utc_start(pid)),
    )
    .unwrap();
    let o = sessions(&s, &[]);
    live.kill().unwrap();
    live.wait().unwrap();
    let text = out(&o);
    no_raw_control_bytes(&text);
    assert!(
        text.contains("\\u{1b}") && text.contains("\\u{7}"),
        "{text}"
    );
    assert_eq!(text.matches('\t').count(), 3, "no forged column: {text:?}");
}

#[test]
fn ignored_records_with_control_characters_are_shown_escaped_with_all() {
    let s = Setup::new();
    let dir = registry(&s);
    std::fs::write(
        dir.join("4194010.json"),
        hostile_record(4_194_010, "Fri Nov 6 03:04:05 2026"),
    )
    .unwrap();
    let text = out(&sessions(&s, &["--all"]));
    let ignored: Vec<&str> = text.lines().filter(|l| l.starts_with("ignored")).collect();
    assert_eq!(ignored.len(), 1, "{text:?}");
    no_raw_control_bytes(&format!("{}\n", ignored[0]));
    assert!(
        ignored[0].contains("\\u{1b}") && ignored[0].contains("\\u{7}"),
        "{text}"
    );
}

/// A record with a given cwd and name (JSON-escaped by serde), for the full display tests.
fn record_with(pid: u32, start: &str, cwd: &str, name: &str) -> String {
    serde_json::json!({
        "pid": pid, "sessionId": format!("sess-{pid}"), "cwd": cwd, "name": name,
        "procStart": start, "pidDomain": domain(),
    })
    .to_string()
}

fn listed_row(setup: &Setup, cwd: &str, name: &str) -> String {
    let dir = registry(setup);
    let mut live = fake_claude(&setup.home());
    let pid = live.id();
    wait_until_visible(pid);
    std::fs::write(
        dir.join(format!("{pid}.json")),
        record_with(pid, &utc_start(pid), cwd, name),
    )
    .unwrap();
    let o = sessions(setup, &[]);
    live.kill().unwrap();
    live.wait().unwrap();
    out(&o)
}

#[test]
fn a_long_directory_and_a_non_ascii_one_are_listed_whole() {
    let long = format!("/work/{}", "d".repeat(300));
    let s = Setup::new();
    let text = listed_row(&s, &long, "n");
    let cols: Vec<&str> = text.trim_end_matches('\n').split('\t').collect();
    assert_eq!(cols.len(), 4, "{text:?}");
    assert_eq!(cols[2], long);
    let jp = "/work/\u{65e5}\u{672c}\u{8a9e}";
    let s = Setup::new();
    let text = listed_row(&s, jp, "\u{540d}\u{524d}");
    let cols: Vec<&str> = text.trim_end_matches('\n').split('\t').collect();
    assert_eq!((cols[1], cols[2]), ("\u{540d}\u{524d}", jp), "{text:?}");
}

#[test]
fn escapes_bidi_tab_and_newline_in_a_directory_stay_escaped_in_the_full_display() {
    let s = Setup::new();
    let text = listed_row(&s, "/a\u{1b}[2J\u{202e}b\tc\nd", "n");
    assert_eq!(text.matches('\n').count(), 1, "{text:?}");
    assert_eq!(text.matches('\t').count(), 3, "{text:?}");
    assert!(
        text.contains("\\u{1b}")
            && text.contains("\\u{202e}")
            && text.contains("\\u{9}")
            && text.contains("\\u{a}"),
        "{text:?}"
    );
    assert!(
        !text.contains('\u{1b}') && !text.contains('\u{202e}'),
        "{text:?}"
    );
}

//! #3198: a member command's lease source reads klatch's Codex session records (`harness/codex` under klatch's home), so
//! another member sees that the Codex session holding a claim has ended. The record rules themselves are unit tested in
//! `gateway/sys_lease`; this is the wiring into the command.

mod common;

use common::*;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};

const THREAD: &str = "019a1b2c-3d4e-7f80-9a0b-1c2d3e4f5a6b";

/// `klatch` as the member `cx` of a Codex session, with the hook's JSON (when given) on standard input.
fn codex(h: &Home, args: &[&str], stdin: &str) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_clear()
        .env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("HOME", &h.0)
        .env("KLATCH_NAME", "cx")
        .env("CODEX_THREAD_ID", THREAD)
        .current_dir(&h.0)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(
        o.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A record naming this test's own process: it runs, but it is not `codex`, so the recorded session is gone.
fn record_of_an_ended_session(h: &Home) {
    let dir = h.0.join("harness").join("codex");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let pid = std::process::id();
    let path = dir.join(format!("{pid}.json"));
    let record = serde_json::json!({
        "pid": pid,
        "sessionId": THREAD,
        "cwd": "/w",
        "procStart": "Thu Jan  1 00:00:00 1970",
        "pidDomain": klatch::harness::this_pid_domain(),
    });
    std::fs::write(&path, record.to_string()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn a_member_command_sees_that_a_codex_holders_session_has_ended() {
    let h = Home::new().with_store();
    codex(&h, &["join", "lobby"], "");
    // a hook notes the session id for the member, as every hook of a real Codex session does
    let payload = format!(r#"{{"session_id":"{THREAD}","hook_event_name":"PostToolUse"}}"#);
    codex(&h, &["hook", "--event", "PostToolUse"], &payload);
    codex(&h, &["claim", "lobby", "src/a.rs"], "");
    h.ok("other", &["join", "lobby"]);

    let before = h.ok("other", &["claims", "lobby", "--probe"]);
    assert!(before.contains("src/a.rs"), "{before}");
    assert!(!before.contains("holder session ended"), "{before}");

    record_of_an_ended_session(&h);
    let after = h.ok("other", &["claims", "lobby", "--probe"]);
    assert!(after.contains("holder session ended"), "{after}");
}

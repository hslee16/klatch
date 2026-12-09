//! `klatch serve --stdio` of a worker that holds a key bundle (#2344): the session proved the token of that bundle, so
//! once the credential is revoked and another is issued for the same member, the open session is still refused.
mod common;

use common::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn issue(h: &Home, file: &str) -> std::path::PathBuf {
    let out = h.0.join(file);
    let o = h.launcher(&[
        "worker",
        "issue",
        "w-1",
        "--clearance",
        "internal",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(
        o.status.success(),
        "issue failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

/// The next `response` with `id`, other frames skipped.
fn response(out: &mut impl BufRead, id: &str) -> serde_json::Value {
    loop {
        let mut line = String::new();
        assert!(out.read_line(&mut line).unwrap() > 0, "closed before {id}");
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        if v["type"] == "response" && v["id"] == id {
            return v;
        }
    }
}

#[test]
fn an_open_stdio_session_stays_refused_after_its_credential_is_revoked_and_reissued() {
    let h = Home::new();
    let bundle = issue(&h, "first.bundle");
    let fake = h.0.join("fake-home");
    std::fs::create_dir_all(&fake).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .detached()
        .env_remove("KLATCH_NAME")
        .env_remove("KLATCH_KEY_DIR")
        .env("HOME", &fake)
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_IDENTITY_FILE", &bundle)
        .args(["serve", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    writeln!(stdin, "{}", request("j1", "join", r#"{"room":"r"}"#)).unwrap();
    assert_eq!(response(&mut stdout, "j1")["ok"], true);

    // the session is idle through the revoke and the reissue
    assert!(h.launcher(&["worker", "revoke", "w-1"]).status.success());
    let second = issue(&h, "second.bundle");

    let post = request(
        "p1",
        "post",
        r#"{"room":"r","body":"from the old session"}"#,
    );
    // the session may already have ended on its own tick (#2502): the write finds the pipe closed and the output ends;
    // if not, the post is refused as replaced. It never succeeds.
    let _ = writeln!(stdin, "{post}");
    loop {
        let mut line = String::new();
        if stdout.read_line(&mut line).unwrap() == 0 {
            break;
        }
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        if v["type"] == "response" && v["id"] == "p1" {
            assert_eq!(v["ok"], false, "{v}");
            assert_eq!(v["error"]["code"], "refused", "{v}");
            assert!(v.to_string().contains("was replaced"), "{v}");
            break;
        }
    }
    drop(stdin);
    child.wait().unwrap();

    let history = h.worker(&second, &["history", "r"]);
    let text = String::from_utf8_lossy(&history.stdout);
    assert!(history.status.success(), "{history:?}");
    assert!(!text.contains("from the old session"), "{text}");
}

#[test]
fn an_idle_stdio_session_ends_by_itself_when_its_credential_is_revoked() {
    // nothing is sent after the revoke: the session looks at its credential on its tick and ends (#2502)
    let h = Home::new();
    let bundle = issue(&h, "first.bundle");
    let fake = h.0.join("fake-home");
    std::fs::create_dir_all(&fake).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .detached()
        .env_remove("KLATCH_NAME")
        .env_remove("KLATCH_KEY_DIR")
        .env("HOME", &fake)
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_IDENTITY_FILE", &bundle)
        .args(["serve", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    writeln!(stdin, "{}", request("j1", "join", r#"{"room":"r"}"#)).unwrap();
    assert_eq!(response(&mut stdout, "j1")["ok"], true);

    assert!(h.launcher(&["worker", "revoke", "w-1"]).status.success());

    // the input stays open; the end of the output is the session ending (a test that hangs here is a session that did not)
    let mut seen = Vec::new();
    loop {
        let mut line = String::new();
        if stdout.read_line(&mut line).unwrap() == 0 {
            break;
        }
        seen.push(serde_json::from_str::<serde_json::Value>(&line).unwrap());
    }
    assert!(
        seen.iter()
            .any(|f| f["type"] == "refusal" && f["rule"] == "credential" && f["request"].is_null()),
        "{seen:?}"
    );
    child.wait().unwrap();
    drop(stdin);
}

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
    writeln!(stdin, "{post}").unwrap();
    let answer = response(&mut stdout, "p1");
    assert_eq!(answer["ok"], false, "{answer}");
    assert_eq!(answer["error"]["code"], "refused", "{answer}");
    assert!(answer.to_string().contains("was replaced"), "{answer}");
    drop(stdin);
    child.wait().unwrap();

    let history = h.worker(&second, &["history", "r"]);
    let text = String::from_utf8_lossy(&history.stdout);
    assert!(history.status.success(), "{history:?}");
    assert!(!text.contains("from the old session"), "{text}");
}

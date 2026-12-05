//! Replay on `klatch serve --stdio` (#2267). Standard input and output of a child process are not a network, but a
//! recording of the requests a worker sent can be fed to a later process. What replay means here: the request lines
//! carry no credential at all (identity is the process's environment, a key bundle for a worker), so a recorded line
//! has no authority of its own. Fed to a process with the same bundle it is as good as the bundle, no better: refused
//! once the credential is revoked or has expired, and while the credential lives it is taken again (there is no nonce;
//! the identical-repeat flood rule stops a second identical post for 60 s, which is not replay protection). Fed to a
//! process of another identity it acts as that identity, never as the worker that sent it.
mod common;

use common::*;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn issue(h: &Home, member: &str, extra: &[&str]) -> PathBuf {
    let out = h.0.join(format!("{member}.bundle"));
    let mut args = vec![
        "worker",
        "issue",
        member,
        "--clearance",
        "internal",
        "--out",
        out.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let o = h.launcher(&args);
    assert!(o.status.success(), "issue failed: {}", text(&o));
    out
}

/// Feed `lines` to `klatch serve --stdio` as the holder of `bundle`.
fn serve_with_bundle(h: &Home, bundle: &Path, lines: &[String]) -> Output {
    let fake = h.0.join("fake-home");
    std::fs::create_dir_all(&fake).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .detached()
        .env_remove("KLATCH_NAME")
        .env_remove("KLATCH_KEY_DIR")
        .env("HOME", &fake)
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_IDENTITY_FILE", bundle)
        .args(["serve", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for l in lines {
            let _ = writeln!(stdin, "{l}");
        }
    }
    drop(child.stdin.take());
    child.wait_with_output().unwrap()
}

/// The recording: a join and a post, as a worker's client would have written them.
fn recording(body: &str) -> Vec<String> {
    vec![
        request("j1", "join", r#"{"room":"r"}"#),
        request("p1", "post", &format!(r#"{{"room":"r","body":"{body}"}}"#)),
    ]
}

fn bodies(h: &Home) -> String {
    h.ok("watcher", &["history", "r", "--last", "50"])
}

fn ok_frames(o: &Output) -> usize {
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter(|l| l.contains(r#""type":"response""#) && l.contains(r#""ok":true"#))
        .count()
}

#[test]
fn a_recording_fed_to_a_process_with_a_revoked_bundle_is_refused_and_posts_nothing() {
    let h = Home::new();
    let b = issue(&h, "w-1", &[]);
    let lines = recording("the original");
    let first = serve_with_bundle(&h, &b, &lines);
    assert!(
        first.status.success() && ok_frames(&first) == 2,
        "{}",
        text(&first)
    );
    assert!(h.launcher(&["worker", "revoke", "w-1"]).status.success());
    let again = serve_with_bundle(&h, &b, &lines);
    assert!(
        !again.status.success() && text(&again).contains("revoked"),
        "{}",
        text(&again)
    );
    assert_eq!(ok_frames(&again), 0, "{}", text(&again));
    assert_eq!(bodies(&h).matches("the original").count(), 1);
}

#[test]
fn a_recording_fed_to_a_process_with_an_expired_bundle_is_refused_and_posts_nothing() {
    let h = Home::new();
    // the shortest life is one second; the first run is not asserted on, since a loaded runner may start it late (see
    // worker.rs, a_credential_expires_on_its_own), so the recording is only ever asserted refused
    let b = issue(&h, "w-1", &["--ttl", "1"]);
    std::thread::sleep(std::time::Duration::from_millis(2200));
    let again = serve_with_bundle(&h, &b, &recording("too late"));
    assert!(
        !again.status.success() && text(&again).contains("expired"),
        "{}",
        text(&again)
    );
    assert_eq!(ok_frames(&again), 0, "{}", text(&again));
    assert!(!bodies(&h).contains("too late"));
}

#[test]
fn a_recording_fed_to_a_process_of_another_identity_acts_as_that_identity_never_as_the_worker() {
    let h = Home::new();
    let b = issue(&h, "w-1", &[]);
    let lines = recording("recorded from w-1");
    let first = serve_with_bundle(&h, &b, &lines);
    assert!(first.status.success(), "{}", text(&first));
    let fed = recording("fed to mallory");
    let fed: Vec<&str> = fed.iter().map(String::as_str).collect();
    let frames = h.serve("mallory", &fed);
    assert!(
        format!("{frames:?}").contains(r#"member: "mallory", attribution: Unattributed"#),
        "{frames:?}"
    );
    let history = bodies(&h);
    let line_of = |needle: &str| {
        history
            .lines()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no line with {needle:?}: {history}"))
            .to_string()
    };
    assert!(line_of("recorded from w-1").contains("w-1"), "{history}");
    let replayed = line_of("fed to mallory");
    assert!(
        replayed.contains("mallory") && !replayed.contains("w-1"),
        "{replayed}"
    );
}

#[test]
fn a_recording_fed_to_a_process_with_a_live_bundle_is_taken_again_a_fact_and_not_a_defence() {
    let h = Home::new();
    let b = issue(&h, "w-1", &[]);
    let lines = recording("said once");
    let first = serve_with_bundle(&h, &b, &lines);
    let second = serve_with_bundle(&h, &b, &lines);
    // the join and the identity are accepted again; only the 60 s identical-post rule refuses the second post
    assert_eq!(ok_frames(&first), 2, "{}", text(&first));
    assert_eq!(ok_frames(&second), 1, "{}", text(&second));
    assert!(
        text(&second).contains("same as your message"),
        "{}",
        text(&second)
    );
    assert_eq!(bodies(&h).matches("said once").count(), 1);
}

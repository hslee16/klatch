//! #2463: how the Rust client ends its stdio child. The input is closed, the child has 10 seconds to exit and is then
//! killed, as the Python and TypeScript clients do (#2414). The gateway here is a fake: a shell script. A child that
//! "stays" ends by itself after 40 seconds, so a client that waits for it fails these tests instead of hanging them.
#![cfg(unix)]

mod common;

use common::Home;
use klatch::client::{Client, Error};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HELLO: &str = r#"echo '{"v":1,"type":"hello","member":"m","attribution":"unattributed","clearance":"public"}'"#;
const NOT_HELLO: &str = r#"echo '{"v":1,"type":"caught_up","room":"r","seq":0}'"#;

/// Longer than the 10 seconds a child is given, well under the 40 a child that stays lives.
const PROMPT: Duration = Duration::from_secs(30);

/// Write `body` as an executable script. A separate process writes it, so no thread of this one can fork while the file
/// is open for writing, which Linux would answer with "Text file busy" when the script is run.
fn gateway(h: &Home, body: &str) -> PathBuf {
    let path = h.0.join("gateway");
    let status = Command::new("/bin/sh")
        .args([
            "-c",
            r#"printf '#!/bin/sh\n%s\n' "$1" > "$2" && chmod 700 "$2""#,
        ])
        .args(["sh", body])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    path
}

fn connect(binary: &Path) -> klatch::client::Result<Client> {
    let path = std::env::var("PATH").unwrap_or_default();
    Client::connect(binary, &[("PATH".to_string(), path)])
}

/// The script line that records the process id in `file`.
fn note_pid(variable: &str, file: &Path) -> String {
    format!("echo {variable} > '{}'", file.display())
}

fn pid_in(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap().trim().to_string()
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// A gateway that says hello and then does not end when its input does. Returns the client and the child's pid file.
fn staying(h: &Home) -> (Client, PathBuf) {
    let pid = h.0.join("pid");
    let body = format!("{}\n{HELLO}\nexec sleep 40", note_pid("$$", &pid));
    (connect(&gateway(h, &body)).unwrap(), pid)
}

/// The child had its time to end by itself, was then killed, and was reaped.
fn assert_killed_after_the_wait(started: Instant, pid_file: &Path) {
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(9), "killed too soon: {took:?}");
    assert!(took < PROMPT, "waited for the child: {took:?}");
    assert!(!alive(&pid_in(pid_file)), "the child is still there");
}

#[test]
fn a_failed_hello_ends_a_child_that_stays_and_then_returns_the_error() {
    let h = Home::new();
    let pid = h.0.join("pid");
    let body = format!("{}\n{NOT_HELLO}\nexec sleep 40", note_pid("$$", &pid));
    let binary = gateway(&h, &body);
    let started = Instant::now();
    let e = connect(&binary).err().expect("an error");
    assert!(matches!(e, Error::Protocol(_)), "{e}");
    assert_killed_after_the_wait(started, &pid);
}

#[test]
fn close_kills_a_child_that_stays_and_answers_minus_one() {
    let h = Home::new();
    let (client, pid) = staying(&h);
    let started = Instant::now();
    assert_eq!(client.close().unwrap(), -1);
    assert_killed_after_the_wait(started, &pid);
}

#[test]
fn drop_kills_a_child_that_stays() {
    let h = Home::new();
    let (client, pid) = staying(&h);
    let started = Instant::now();
    drop(client);
    assert_killed_after_the_wait(started, &pid);
}

#[test]
fn a_child_that_takes_a_moment_to_end_is_not_killed() {
    let h = Home::new();
    let body = format!("{HELLO}\ncat > /dev/null\nsleep 1\nexit 3");
    let client = connect(&gateway(&h, &body)).unwrap();
    assert_eq!(client.close().unwrap(), 3);
}

#[test]
fn close_does_not_wait_for_a_process_left_holding_the_output() {
    let h = Home::new();
    let pid = h.0.join("pid");
    let body = format!(
        "sleep 40 &\n{}\n{HELLO}\ncat > /dev/null",
        note_pid("$!", &pid)
    );
    let client = connect(&gateway(&h, &body)).unwrap();
    let started = Instant::now();
    assert_eq!(client.close().unwrap(), 0);
    assert!(started.elapsed() < PROMPT);
    // this test started it: end it
    let left = pid_in(&pid);
    assert!(alive(&left), "the process left behind is not the client's");
    Command::new("kill").args(["-9", &left]).status().unwrap();
}

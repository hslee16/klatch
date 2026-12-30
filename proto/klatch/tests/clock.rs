//! End-to-end tests: run the real binary against a throwaway KLATCH_HOME.
mod common;

use common::*;
use std::process::Command;

#[cfg(not(feature = "test-clock"))]
#[test]
fn the_real_build_ignores_klatch_now_so_nobody_can_move_its_clock() {
    let h = Home::new();
    // Claiming to be in the year 2001 must change nothing: alice joined a moment ago.
    let who = who_age_with_now(&h, Some("1000000000"));
    assert!(
        who.contains("alice\tlast seen 0s ago") || who.contains("alice\tlast seen 1s ago"),
        "{who}"
    );
    let version = String::from_utf8_lossy(
        &Command::new(env!("CARGO_BIN_EXE_klatch"))
            .env_remove("KLATCH_IDENTITY_FILE")
            .arg("--version")
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(
        !version.contains("test-clock"),
        "a real build says it is a test build: {version}"
    );
}

#[cfg(feature = "test-clock")]
#[test]
fn the_test_build_honours_klatch_now_and_says_it_is_a_test_build() {
    let h = Home::new();
    let unix = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    };
    let now = unix();
    let who = who_age_with_now(&h, Some(&(now + 700).to_string()));
    // alice joins on the real clock, at `now` or later, so her age on the moved clock is 700 less the whole seconds
    // between reading `now` and the join: never more than 700, and less than it after a slow join (#2449).
    let spent = unix() - now;
    let age: u64 = who
        .split_once("alice\tlast seen ")
        .and_then(|(_, rest)| rest.split_once("s ago"))
        .and_then(|(age, _)| age.parse().ok())
        .unwrap_or_else(|| panic!("no age for alice: {who}"));
    assert!(
        (700u64.saturating_sub(spent)..=700).contains(&age),
        "{spent}s spent: {who}"
    );
    let version = String::from_utf8_lossy(
        &Command::new(env!("CARGO_BIN_EXE_klatch"))
            .env_remove("KLATCH_IDENTITY_FILE")
            .arg("--version")
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(version.contains("test-clock"), "{version}");
}

/// A real process whose program is called `claude` (a copy of klatch's own binary, serving on a pipe), so the liveness
/// check has something true to find.
#[cfg(feature = "test-clock")]
fn fake_claude(h: &Home) -> std::process::Child {
    let program = h.0.join("claude");
    std::fs::copy(env!("CARGO_BIN_EXE_klatch"), &program).unwrap();
    let mut command = Command::new(&program);
    command
        .args(["serve", "--stdio"])
        .env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_NAME", "fake")
        .env("KLATCH_HOME", h.0.join("fake-home"))
        .env("KLATCH_KEY_DIR", h.0.join("fake-keys"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    common::retry_while_busy(|| command.spawn()).unwrap()
}

/// The registry record the harness keeps for the running session `sid`.
#[cfg(feature = "test-clock")]
fn register(h: &Home, pid: u32, sid: &str) {
    let mut start = String::new();
    for _ in 0..500 {
        let out = Command::new("ps")
            .env("TZ", "UTC")
            .args(["-o", "lstart=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        start = String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !start.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        !start.is_empty(),
        "process {pid} never became visible to ps"
    );
    let dir = h.0.join(".claude").join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let record = format!(
        r#"{{"pid":{pid},"sessionId":"{sid}","cwd":"/work/project","name":"n","procStart":"{start}","pidDomain":"{}"}}"#,
        klatch::harness::this_pid_domain()
    );
    std::fs::write(dir.join(format!("{pid}.json")), record).unwrap();
}

/// A hook of session `sid` under the typed name `landing`, at the time in the clock file.
#[cfg(feature = "test-clock")]
fn seat_hook(h: &Home, sid: &str, event: &str) -> String {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = h
        .command_at("landing", &["hook", "--event", event], &h.0, &h.0)
        .env("KLATCH_NOW_FILE", h.0.join("now"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = format!(r#"{{"session_id":"{sid}","hook_event_name":"{event}"}}"#);
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// An idle session runs no hooks, so its seat is not renewed; while its process runs it keeps the seat, and only when
/// the process is gone does another session of the same typed name take it (#3410).
#[cfg(feature = "test-clock")]
#[test]
fn an_idle_holder_keeps_its_seat_while_its_process_runs() {
    let h = Home::new().with_store();
    let at = |later: u64| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        std::fs::write(h.0.join("now"), (now + later).to_string()).unwrap();
    };
    at(0);
    let mut holder = fake_claude(&h);
    register(&h, holder.id(), "sess-one");
    let first = seat_hook(&h, "sess-one", "SessionStart");
    at(600);
    let second = seat_hook(&h, "sess-two", "SessionStart");
    let claim = h
        .command_at(
            "landing",
            &["seat", "claim", "landing", "--session", "sess-two"],
            &h.0,
            &h.0,
        )
        .env("KLATCH_NOW_FILE", h.0.join("now"))
        .output()
        .unwrap();
    let first_again = seat_hook(&h, "sess-one", "UserPromptSubmit");
    holder.kill().unwrap();
    holder.wait().unwrap();
    assert!(first.contains("is now a persistent seat"), "{first}");
    assert!(second.contains("seat-held"), "{second}");
    assert!(
        String::from_utf8_lossy(&claim.stderr).contains("is held by session sess-one"),
        "{claim:?}"
    );
    assert!(!first_again.contains("seat-superseded"), "{first_again}");
    // the holder's process is gone and it has been quiet past the lease
    at(1200);
    let third = seat_hook(&h, "sess-two", "SessionStart");
    assert!(!third.contains("seat-held"), "{third}");
}

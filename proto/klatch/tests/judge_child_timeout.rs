//! The hosted judge's child supervision honours its timeout (#2395). Every child is a `sh` script in this test, never
//! the real `claude` binary, so nothing here calls a model or the network. Each run is on its own thread and the test
//! waits with `recv_timeout`, so a supervision that blocks fails the test instead of hanging the run.

use klatch::gateway::{Invocation, ProcessOutput, run_command};
use std::time::Duration;

#[path = "../src/store/test_dir.rs"]
#[allow(dead_code)] // the shared helper has items this test does not use
mod test_dir;
use test_dir::TestDir;

fn run_script_bounded(
    script: &str,
    stdin: &str,
    timeout: Duration,
    limit: Duration,
) -> Result<ProcessOutput, String> {
    let mut cmd = std::process::Command::new("sh");
    cmd.arg("-c").arg(script);
    let inv = Invocation {
        program: "sh".into(),
        args: vec![],
        env: vec![("PATH".into(), "/bin:/usr/bin".into())],
        cwd: std::env::current_dir().unwrap(),
        stdin: stdin.into(),
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run_command(cmd, &inv, timeout));
    });
    rx.recv_timeout(limit)
        .expect("run_command did not return within the bound: supervision blocks past its timeout")
}

#[test]
fn a_normal_child_returns_its_output() {
    let out = run_script_bounded(
        "cat; echo err >&2",
        "hello",
        Duration::from_secs(10),
        Duration::from_secs(20),
    )
    .unwrap();
    assert_eq!(out.stdout, "hello");
    assert_eq!(out.stderr.trim(), "err");
    assert_eq!(out.code, Some(0));
}

#[test]
fn a_child_that_never_reads_its_stdin_is_stopped_at_the_timeout() {
    // larger than a pipe buffer, so a blocking write before the wait loop would hang
    let big = "x".repeat(4 * 1024 * 1024);
    let r = run_script_bounded(
        "sleep 30",
        &big,
        Duration::from_millis(500),
        Duration::from_secs(10),
    );
    assert!(r.unwrap_err().contains("timed out"));
}

#[test]
fn a_descendant_holding_the_pipe_open_does_not_stall_past_the_timeout() {
    let r = run_script_bounded(
        "sleep 5 & echo started",
        "",
        Duration::from_millis(500),
        Duration::from_secs(10),
    );
    assert!(r.unwrap_err().contains("timed out"));
}

#[test]
fn a_child_that_drips_output_is_stopped_at_the_timeout() {
    let r = run_script_bounded(
        "i=0; while [ $i -lt 600 ]; do echo x; sleep 0.1; i=$((i+1)); done",
        "",
        Duration::from_millis(500),
        Duration::from_secs(10),
    );
    assert!(r.unwrap_err().contains("timed out"));
}

#[test]
fn the_bytes_kept_from_a_child_are_bounded() {
    let out = run_script_bounded(
        "yes x | head -c 20000000",
        "",
        Duration::from_secs(20),
        Duration::from_secs(30),
    )
    .unwrap();
    assert!(out.stdout.len() <= 1024 * 1024);
}

/// Whether process `pid` is gone, asked of `sh` (`kill -0`), polled for up to three seconds.
fn gone_soon(pid: &str) -> bool {
    for _ in 0..30 {
        let alive = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill -0 {pid} 2>/dev/null"))
            .status()
            .unwrap()
            .success();
        if !alive {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

fn descendant_pid(file: &std::path::Path) -> String {
    for _ in 0..30 {
        if let Ok(t) = std::fs::read_to_string(file)
            && t.ends_with('\n')
        {
            return t.trim().to_string();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the child never wrote its descendant's pid");
}

#[test]
fn a_live_child_and_its_descendant_are_both_killed_at_the_timeout() {
    let dir = TestDir::new("judge2698-live");
    let file = dir.join("pid");
    let script = format!("sleep 5 & echo $! > {}; wait", file.display());
    let r = run_script_bounded(&script, "", Duration::from_secs(1), Duration::from_secs(10));
    assert!(r.unwrap_err().contains("timed out"));
    assert!(
        gone_soon(&descendant_pid(&file)),
        "the descendant outlived the timeout"
    );
}

#[test]
fn a_descendant_of_an_exited_child_is_killed_when_it_holds_the_pipe_past_the_timeout() {
    let dir = TestDir::new("judge2698-exited");
    let file = dir.join("pid");
    let script = format!("sleep 5 & echo $! > {}", file.display());
    let r = run_script_bounded(&script, "", Duration::from_secs(1), Duration::from_secs(10));
    assert!(r.unwrap_err().contains("timed out"));
    assert!(
        gone_soon(&descendant_pid(&file)),
        "the descendant outlived the timeout"
    );
}

//! `klatch doctor` warns while a credential of any member is in the last tenth of its own life (#2864, #2947) or has
//! ended idle, says so with an ok line while credentials stand and none is that near, and never prints a token. The time is the injected clock
//! (`KLATCH_NOW_FILE`), so nothing sleeps.
#![cfg(feature = "test-clock")]
mod common;

use common::*;
use std::path::Path;

fn set_clock(clock: &Path, t: i64) {
    std::fs::write(clock, t.to_string()).unwrap();
}

fn doctor(h: &Home, clock: &Path) -> String {
    let mut c = h.launcher_command(&["doctor"]);
    c.env("KLATCH_NOW_FILE", clock);
    let o = c.output().unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
}

fn credential_lines(t: &str) -> Vec<&str> {
    t.lines()
        .filter(|l| l.contains("credentials") && !l.starts_with(' '))
        .collect()
}

/// Issue `member` at the clock's second with an idle timeout of `ttl` and a hard life of `max_life` seconds; returns the
/// token line of its bundle.
fn issue(h: &Home, clock: &Path, member: &str, ttl: &str, max_life: &str) -> String {
    let bundle = h.0.join(format!("{member}.bundle"));
    let out = h.launcher_typing_env(
        &[
            "worker",
            "issue",
            member,
            "--clearance",
            "internal",
            "--out",
            bundle.to_str().unwrap(),
            "--ttl",
            ttl,
            "--max-life",
            max_life,
        ],
        &[],
        &[("KLATCH_NOW_FILE", clock)],
    );
    assert!(out.ok(), "issue failed: {}", out.text);
    std::fs::read_to_string(&bundle)
        .unwrap()
        .lines()
        .find(|l| l.starts_with("token "))
        .unwrap()
        .to_string()
}

#[test]
fn doctor_says_nothing_of_credentials_when_there_are_none() {
    let h = Home::new();
    h.set_passphrase();
    let clock = h.0.join("clock");
    set_clock(&clock, 1_800_000_000);
    let t = doctor(&h, &clock);
    assert!(credential_lines(&t).is_empty(), "{t}");
}

#[test]
fn doctor_warns_in_the_last_tenth_of_the_life_and_is_ok_before_it_and_never_prints_a_token() {
    let h = Home::new();
    let clock = h.0.join("clock");
    let start = 1_800_000_000;
    set_clock(&clock, start);
    // a hard life of 25 hours, so the last tenth is its last 9000 seconds; the idle timeout never ends it first
    let token = issue(&h, &clock, "svc-1", "90000", "90000");
    let secret = token.split(' ').nth(1).unwrap();
    for t in [start, start + 80_999] {
        set_clock(&clock, t);
        let report = doctor(&h, &clock);
        let l = credential_lines(&report);
        assert_eq!(l.len(), 1, "{report}");
        assert!(l[0].starts_with("ok"), "{report}");
    }
    set_clock(&clock, start + 81_000);
    let t = doctor(&h, &clock);
    let l = credential_lines(&t);
    assert_eq!(l.len(), 1, "{t}");
    assert!(l[0].starts_with("warn"), "{t}");
    assert!(
        l[0].contains("svc-1") && l[0].contains("ends in 2h 30m"),
        "{t}"
    );
    assert!(t.contains("fix:"), "{t}");
    assert!(!t.contains(secret), "a token reached the report: {t}");
}

#[test]
fn doctor_names_a_credential_that_ended_idle_long_before_its_hard_end() {
    let h = Home::new();
    let clock = h.0.join("clock");
    let start = 1_800_000_000;
    set_clock(&clock, start);
    issue(&h, &clock, "svc-1", "3600", "90000");
    set_clock(&clock, start + 3600);
    let t = doctor(&h, &clock);
    let l = credential_lines(&t);
    assert_eq!(l.len(), 1, "{t}");
    assert!(
        l[0].starts_with("warn") && l[0].contains("svc-1 has ended"),
        "{t}"
    );
}

#[test]
fn doctor_ignores_a_revoked_or_ended_credential() {
    let h = Home::new();
    let clock = h.0.join("clock");
    let start = 1_800_000_000;
    set_clock(&clock, start);
    issue(&h, &clock, "svc-1", "3600", "3600");
    let r = h.launcher(&["worker", "revoke", "svc-1"]);
    assert!(r.status.success());
    let t = doctor(&h, &clock);
    assert!(credential_lines(&t).is_empty(), "{t}");
    issue(&h, &clock, "svc-2", "3600", "3600");
    set_clock(&clock, start + 7200);
    let t = doctor(&h, &clock);
    assert!(credential_lines(&t).is_empty(), "{t}");
}

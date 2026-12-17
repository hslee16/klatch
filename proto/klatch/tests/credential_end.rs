//! `klatch credential-end` (#2864): a member holding a key bundle reads when its own credential ends, with no admin
//! passphrase, so the gh-watch receiver can record it for `gh-watch status`. Only the bundle's member, only a time:
//! never a token or a hash. The time is the injected clock (`KLATCH_NOW_FILE`), so nothing sleeps.
#![cfg(feature = "test-clock")]
mod common;

use common::*;
use std::path::{Path, PathBuf};

const START: i64 = 1_800_000_000;

fn set_clock(clock: &Path, t: i64) {
    std::fs::write(clock, t.to_string()).unwrap();
}

fn issue(h: &Home, clock: &Path, member: &str, ttl: &str, max_life: &str) -> PathBuf {
    let bundle = h.0.join(format!("{member}.bundle"));
    let out = h.launcher_typing_env(
        &[
            "worker",
            "issue",
            member,
            "--clearance",
            "public",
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
    bundle
}

fn end(h: &Home, clock: &Path, bundle: &Path) -> String {
    let o = h.worker_with_env(bundle, &["credential-end"], &[("KLATCH_NOW_FILE", clock)]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn a_member_reads_the_hard_end_of_its_own_credential_only() {
    let h = Home::new();
    h.set_passphrase();
    let clock = h.0.join("clock");
    set_clock(&clock, START);
    let mine = issue(&h, &clock, "svc-1", "3600", "90000");
    let other = issue(&h, &clock, "svc-2", "3600", "7200");
    assert_eq!(end(&h, &clock, &mine), format!("{}\n", START + 90_000));
    assert_eq!(end(&h, &clock, &other), format!("{}\n", START + 7200));
}

#[test]
fn an_idle_lapsed_credential_reads_as_ended_when_it_lapsed() {
    let h = Home::new();
    h.set_passphrase();
    let clock = h.0.join("clock");
    set_clock(&clock, START);
    let mine = issue(&h, &clock, "svc-1", "3600", "90000");
    set_clock(&clock, START + 7200);
    assert_eq!(end(&h, &clock, &mine), format!("{}\n", START + 3600));
}

#[test]
fn a_revoked_credential_reads_as_none() {
    let h = Home::new();
    h.set_passphrase();
    let clock = h.0.join("clock");
    set_clock(&clock, START);
    let mine = issue(&h, &clock, "svc-1", "3600", "90000");
    assert!(h.launcher(&["worker", "revoke", "svc-1"]).status.success());
    assert_eq!(end(&h, &clock, &mine), "none\n");
}

#[test]
fn the_warning_start_is_the_last_tenth_of_the_life_and_the_plain_answer_is_unchanged() {
    let h = Home::new();
    h.set_passphrase();
    let clock = h.0.join("clock");
    set_clock(&clock, START);
    let mine = issue(&h, &clock, "svc-1", "3600", "90000");
    let o = h.worker_with_env(
        &mine,
        &["credential-end", "--warn-from"],
        &[("KLATCH_NOW_FILE", &clock)],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        format!("{} {}\n", START + 90_000, START + 81_000)
    );
    assert_eq!(end(&h, &clock, &mine), format!("{}\n", START + 90_000));
}

#[test]
fn without_a_bundle_there_is_nothing_to_read() {
    let h = Home::new();
    h.set_passphrase();
    let o = h.launcher_command(&["credential-end"]).output().unwrap();
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("KLATCH_IDENTITY_FILE"), "{err}");
}

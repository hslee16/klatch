//! `klatch init --stop-mail` (#3059, #3157): the consent for the blocking Stop hook of a headless worker lives in the
//! hook commands. Fixture settings files in a throwaway project and home only.
mod common;

use common::*;

const ARGS: [&str; 4] = ["--scope", "project", "--yes", "--no-machine-status"];

fn with(extra: &[&'static str]) -> Vec<&'static str> {
    let mut v = ARGS.to_vec();
    v.extend(extra.iter().copied());
    v
}

fn cmds(v: &serde_json::Value, event: &str) -> Vec<String> {
    v["hooks"][event]
        .as_array()
        .map_or_else(Vec::new, |_| hook_cmds(v, event))
}

fn has_flag(v: &serde_json::Value, event: &str, flag: &str) -> Vec<bool> {
    cmds(v, event)
        .iter()
        .map(|c| c.split(' ').any(|w| w == flag))
        .collect()
}

#[test]
fn stop_mail_is_off_unless_asked_for() {
    let s = Setup::new();
    s.init(&ARGS, "");
    let v = Setup::read(&s.project_settings());
    assert!(cmds(&v, "Stop").is_empty());
    assert_eq!(has_flag(&v, "PostToolUse", "--stop-mail"), vec![false]);
}

#[test]
fn stop_mail_flags_post_tool_use_and_adds_one_stop_hook_that_carries_it() {
    let s = Setup::new();
    let o = s.init(&with(&["--stop-mail"]), "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = Setup::read(&s.project_settings());
    assert_eq!(has_flag(&v, "PostToolUse", "--stop-mail"), vec![true]);
    let stop = cmds(&v, "Stop");
    assert_eq!(stop.len(), 1, "{stop:?}");
    assert!(
        stop[0].ends_with("--discover hook --event Stop --stop-mail"),
        "{}",
        stop[0]
    );
    // it gives no other consent
    for flag in [
        "--checkpoint",
        "--machine-status",
        "--passive-claims",
        "--stop-warn",
    ] {
        assert_eq!(has_flag(&v, "PostToolUse", flag), vec![false], "{flag}");
    }
}

#[test]
fn a_plain_rerun_keeps_stop_mail_and_no_stop_mail_removes_it() {
    let s = Setup::new();
    s.init(&with(&["--stop-mail"]), "");
    let before = std::fs::read(s.project_settings()).unwrap();
    let o = s.init(&ARGS, "");
    assert!(out(&o).contains("already up to date"), "{}", out(&o));
    assert_eq!(std::fs::read(s.project_settings()).unwrap(), before);
    s.init(&with(&["--no-stop-mail"]), "");
    let v = Setup::read(&s.project_settings());
    assert!(cmds(&v, "Stop").is_empty());
    assert_eq!(has_flag(&v, "PostToolUse", "--stop-mail"), vec![false]);
}

//! A rewrite of a settings file keeps its mode (#1722): a 0600 file never becomes 0644, not even briefly, and a symlinked
//! settings file stays a symlink. Every test runs the real binary against a throwaway HOME and project directory; the
//! real ~/.claude, ~/.codex and ~/.klatch are never touched. Unix only: modes are a unix notion.
#![cfg(unix)]
mod common;

use common::*;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};

const EXISTING: &str =
    "{\n  \"permissions\": {\"allow\": [\"Bash(ls)\"]},\n  \"env\": {\"TOKEN\": \"hunter2\"}\n}\n";

fn put(path: &Path, mode: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .unwrap();
    std::io::Write::write_all(&mut f, EXISTING.as_bytes()).unwrap();
    // The umask may have narrowed it; the fixture must be exactly `mode`.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// Nothing but the settings file itself is left in its directory: no temp file, whatever its mode.
fn assert_no_leftovers(path: &Path, others: &[&str]) {
    let mut names: Vec<String> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut want: Vec<String> = others.iter().map(|s| s.to_string()).collect();
    want.push(path.file_name().unwrap().to_string_lossy().into_owned());
    want.sort();
    assert_eq!(names, want, "a temp file was left beside the settings");
}

#[test]
fn init_keeps_a_0600_project_settings_file_0600() {
    let s = Setup::new();
    put(&s.project_settings(), 0o600);
    let o = s.init(&["--scope", "project", "--yes"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out(&o).contains("wrote"), "got: {}", out(&o));
    assert_eq!(mode(&s.project_settings()), 0o600);
    let v = Setup::read(&s.project_settings());
    assert_eq!(v["env"]["TOKEN"], "hunter2", "the user's own setting stays");
    assert!(!hook_cmds(&v, "SessionStart").is_empty());
    assert_no_leftovers(&s.project_settings(), &[]);
}

#[test]
fn init_keeps_a_0600_user_settings_file_0600_and_a_0640_one_0640() {
    let s = Setup::new();
    put(&s.user_settings(), 0o600);
    assert!(s.init(&["--scope", "user", "--yes"], "").status.success());
    assert_eq!(mode(&s.user_settings()), 0o600);
    assert_no_leftovers(&s.user_settings(), &[]);

    let t = Setup::new();
    put(&t.user_settings(), 0o640);
    assert!(t.init(&["--scope", "user", "--yes"], "").status.success());
    assert_eq!(
        mode(&t.user_settings()),
        0o640,
        "the mode is kept, not forced to 0600"
    );
}

#[test]
fn init_wake_keeps_the_mode() {
    let s = Setup::new();
    put(&s.project_settings(), 0o600);
    let o = s.init(&["--scope", "project", "--yes", "--wake-inbox"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(mode(&s.project_settings()), 0o600);
}

#[test]
fn consent_keeps_the_mode() {
    let s = Setup::new();
    put(&s.project_settings(), 0o600);
    assert!(
        s.init(&["--scope", "project", "--yes"], "")
            .status
            .success()
    );
    let o = s.klatch(
        "consent",
        &["join", "off", "--scope", "project", "--yes"],
        "",
    );
    assert!(out(&o).contains("wrote"), "got: {}", out(&o));
    assert_eq!(mode(&s.project_settings()), 0o600);
    assert_no_leftovers(&s.project_settings(), &[]);
}

#[test]
fn uninstall_keeps_the_mode() {
    let s = Setup::new();
    put(&s.project_settings(), 0o600);
    assert!(
        s.init(&["--scope", "project", "--yes"], "")
            .status
            .success()
    );
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(out(&o).contains("wrote"), "got: {}", out(&o));
    assert_eq!(mode(&s.project_settings()), 0o600);
    assert_no_leftovers(&s.project_settings(), &[]);
}

#[test]
fn init_codex_keeps_a_0600_hooks_file_0600() {
    let s = Setup::new();
    let dir = s.home().join("codex-here");
    let file = dir.join("hooks.json");
    put(&file, 0o600);
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .current_dir(s.project())
        .env("HOME", s.home())
        .env("CODEX_HOME", &dir)
        .args(["init", "--codex", "--yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let o = {
        let _ = child.stdin.take();
        child.wait_with_output().unwrap()
    };
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out(&o).contains("wrote"), "got: {}", out(&o));
    assert_eq!(mode(&file), 0o600);
    assert_no_leftovers(&file, &[]);
}

#[test]
fn a_new_file_in_a_private_directory_is_0600_and_in_an_open_one_0644() {
    let s = Setup::new();
    let dir = s.project().join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        s.init(&["--scope", "project", "--yes"], "")
            .status
            .success()
    );
    assert_eq!(mode(&s.project_settings()), 0o600);

    let t = Setup::new();
    let dir = t.project().join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        t.init(&["--scope", "project", "--yes"], "")
            .status
            .success()
    );
    assert_eq!(mode(&t.project_settings()), 0o644);
}

#[test]
fn a_symlinked_settings_file_stays_a_symlink_and_its_target_is_rewritten_with_its_mode() {
    let s = Setup::new();
    let real = s.home().join("dotfiles/settings.real.json");
    put(&real, 0o600);
    let link = s.project_settings();
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(&real, &link).unwrap();
    let o = s.init(&["--scope", "project", "--yes"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let meta = std::fs::symlink_metadata(&link).unwrap();
    assert!(meta.file_type().is_symlink(), "the symlink was replaced");
    assert_eq!(std::fs::read_link(&link).unwrap(), real);
    assert_eq!(mode(&real), 0o600);
    let v = Setup::read(&real);
    assert!(
        !hook_cmds(&v, "SessionStart").is_empty(),
        "the target got the hooks"
    );
    assert_eq!(v["env"]["TOKEN"], "hunter2");
    assert_no_leftovers(&real, &[]);
}

#[test]
fn a_stale_temp_file_with_a_loose_mode_or_a_planted_symlink_is_never_written_through() {
    let s = Setup::new();
    put(&s.project_settings(), 0o600);
    let dir = s.project_settings().parent().unwrap().to_path_buf();
    let victim = s.home().join("victim.txt");
    std::fs::write(&victim, "keep\n").unwrap();
    symlink(&victim, dir.join("settings.local.json.klatch-tmp")).unwrap();
    let o = s.init(&["--scope", "project", "--yes"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep\n");
    assert_eq!(mode(&s.project_settings()), 0o600);
    assert_no_leftovers(&s.project_settings(), &[]);
}

#[test]
fn a_strict_umask_does_not_narrow_the_mode_either() {
    let s = Setup::new();
    put(&s.project_settings(), 0o644);
    let o = Command::new("sh")
        .arg("-c")
        .arg("umask 077; exec \"$0\" init --scope project --yes")
        .arg(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .current_dir(s.project())
        .env("HOME", s.home())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(mode(&s.project_settings()), 0o644);
}

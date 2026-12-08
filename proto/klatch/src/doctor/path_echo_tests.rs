//! #1805: `klatch doctor` names the binary, the settings files, the store, the key directory, the archives and the
//! registry in its lines; each path from a flag, an environment variable or a settings file is escaped. Every test
//! drives the real line builder with a path holding an escape sequence, a bidi override and a zero width character.

use super::{Report, binary_line, hooks, session, store};
use crate::path_echo_fixture::{ESCAPED, NASTY, Scratch, clean, nasty_gone};
use klatch::store::{ArchiveInfo, ArchiveState};
use std::path::Path;

fn lines(r: &Report) -> String {
    r.lines
        .iter()
        .map(|l| format!("{} {}", l.1, l.2.clone().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn report() -> Report {
    Report { lines: Vec::new() }
}

#[test]
fn the_binary_line_escapes_the_path_of_the_binary() {
    clean(&binary_line(&nasty_gone()));
}

#[test]
fn the_key_directory_is_escaped() {
    clean(&store::key_dir_place(std::ffi::OsStr::new(NASTY)));
}

#[test]
fn the_registry_line_escapes_the_directory() {
    clean(&session::no_registry_line(&nasty_gone()));
}

#[test]
fn a_store_with_no_file_or_a_plain_one_is_named_escaped() {
    let db = nasty_gone().join("rooms.db");
    let (_, line, _) = store::unkeyed_store(&db).expect("no store yet");
    clean(&line);
    let s = Scratch::new("doc-plain");
    let plain = s.nasty().join("rooms.db");
    std::fs::write(&plain, b"SQLite format 3\0 and more").unwrap();
    let (_, line, _) = store::unkeyed_store(&plain).expect("a plaintext store");
    clean(&line);
}

#[test]
fn every_answer_about_an_encrypted_store_names_it_escaped() {
    use store::KeyState;
    let db = nasty_gone().join("rooms.db");
    let known = klatch::store::SCHEMA_VERSION;
    for found in [
        Ok(KeyState::WrongKey("why".into())),
        Ok(KeyState::DoesNotOpen("why".into())),
        Ok(KeyState::Opens(known - 1)),
        Ok(KeyState::Opens(known)),
        Ok(KeyState::Opens(known + 1)),
        Ok(KeyState::Missing),
    ] {
        let mut r = report();
        store::report_key(&mut r, &db, "the macOS Keychain", found);
        clean(&lines(&r));
    }
}

#[test]
fn a_store_that_cannot_be_written_or_made_is_named_escaped() {
    use store::KeyState;
    let db = nasty_gone().join("rooms.db");
    let unwritable = [(db.clone(), "permission denied".to_string())];
    for found in [
        Ok(KeyState::DoesNotOpen("why".into())),
        Ok(KeyState::Opens(klatch::store::SCHEMA_VERSION)),
    ] {
        let mut r = report();
        store::report_store(&mut r, &db, "the macOS Keychain", found, &unwritable);
        assert_eq!(r.lines.len(), 1);
        clean(&lines(&r));
    }
    let mut r = report();
    store::report_blocked(&mut r, &db, &nasty_gone());
    clean(&lines(&r));
}

#[test]
fn archive_lines_name_the_directory_and_each_bad_file_escaped() {
    let dir = nasty_gone();
    let info = |name: &str, state| ArchiveInfo {
        path: dir.join(name),
        bytes: 10,
        modified: None,
        state,
    };
    let good = ArchiveState::Ok {
        rooms: vec![],
        messages: 1,
        oldest: 0,
        newest: 0,
    };
    let mut r = report();
    store::report_archives(
        &mut r,
        &dir,
        &[
            info("a.db", good),
            info("b.db", ArchiveState::Unreadable("bad pages".into())),
            info("c.db.partial", ArchiveState::Partial),
        ],
    );
    assert_eq!(r.lines.len(), 3);
    for l in &r.lines {
        clean(&l.1);
    }
}

#[test]
fn the_recovery_attempts_line_escapes_the_file() {
    let mut r = report();
    store::report_recovery_attempts(&mut r, 2, &nasty_gone().join("rooms.db.recovery-fails"));
    clean(&lines(&r));
}

fn settings_with(project: &Path, program: &str) {
    let cmd = format!("'{program}' --discover hook --event PostToolUse");
    let value = serde_json::json!({"hooks": {"PostToolUse": [{"hooks": [{"type": "command", "command": cmd}]}]}});
    let file = project.join(".claude").join("settings.local.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, value.to_string()).unwrap();
}

fn hook_lines(project: &Path, exe: &Path) -> String {
    let mut r = report();
    hooks::check_hooks(&mut r, project, None, exe);
    lines(&r)
}

#[test]
fn a_hook_program_that_does_not_exist_is_named_escaped() {
    let s = Scratch::new("doc-hook-gone");
    let project = s.nasty();
    settings_with(&project, &nasty_gone().join("klatch").to_string_lossy());
    clean(&hook_lines(&project, Path::new("/opt/klatch/klatch")));
}

#[test]
fn a_hook_program_that_is_not_this_binary_is_named_escaped_with_this_binary() {
    let s = Scratch::new("doc-hook-other");
    let project = s.nasty();
    let program = project.join("klatch");
    std::fs::write(&program, "").unwrap();
    settings_with(&project, &program.to_string_lossy());
    let out = hook_lines(&project, &nasty_gone());
    clean(&out);
    assert!(out.matches(ESCAPED).count() >= 2, "{out}");
}

#[test]
fn hooks_that_run_this_binary_name_the_settings_file_escaped() {
    let s = Scratch::new("doc-hook-ok");
    let project = s.nasty();
    let program = project.join("klatch");
    std::fs::write(&program, "").unwrap();
    settings_with(&project, &program.to_string_lossy());
    clean(&hook_lines(&project, &program));
}

#[test]
fn a_settings_file_that_cannot_be_read_is_named_escaped() {
    let s = Scratch::new("doc-hook-bad");
    let project = s.nasty();
    let file = project.join(".claude").join("settings.local.json");
    std::fs::create_dir_all(&file).unwrap();
    clean(&hook_lines(&project, Path::new("/opt/klatch/klatch")));
}

#[test]
fn the_stuck_keystore_and_the_archive_failures_name_the_path_escaped() {
    clean(&store::keystore_stuck_line(&nasty_gone().join("rooms.db")));
    clean(&store::archives_no_key_line(&nasty_gone()));
    clean(&store::archives_unlistable_line(&nasty_gone()));
}

//! #1561 item 2: the harness shown for a session comes only from a registry record, as one fixed word chosen by which
//! registry holds the record. A hostile record can make the answer blank, never another text.

use super::harness_records::FsHarnessRecords;
use crate::gateway::HarnessRecords;
use crate::harness::this_uid;
use crate::store::test_dir::TestDir;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

struct Dirs {
    _guard: TestDir,
    claude: PathBuf,
    codex: PathBuf,
}

fn dirs(tag: &str) -> Dirs {
    let guard = TestDir::new(&format!("harness-shown-{tag}"));
    let claude = guard.join("claude");
    let codex = guard.join("codex");
    for d in [&claude, &codex] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    Dirs {
        _guard: guard,
        claude,
        codex,
    }
}

fn source(d: &Dirs) -> FsHarnessRecords {
    FsHarnessRecords::new(d.claude.clone(), d.codex.clone(), this_uid())
}

fn record(pid: u32, session: &str) -> String {
    serde_json::json!({
        "pid": pid,
        "sessionId": session,
        "cwd": "/w",
        "procStart": "Fri Nov  6 03:04:05 2026",
        "pidDomain": "darwin",
    })
    .to_string()
}

fn put(dir: &Path, pid: u32, text: &str) {
    let path = dir.join(format!("{pid}.json"));
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn a_claude_record_shows_claude_code_and_a_codex_record_shows_codex() {
    let d = dirs("each");
    put(&d.claude, 5000, &record(5000, "sess-claude"));
    put(&d.codex, 6000, &record(6000, "sess-codex"));
    let s = source(&d);
    assert_eq!(s.harness_of("sess-claude"), Some("claude-code"));
    assert_eq!(s.harness_of("sess-codex"), Some("codex"));
}

#[test]
fn a_session_with_no_record_or_another_sessions_record_shows_none() {
    let d = dirs("none");
    put(&d.claude, 5000, &record(5000, "sess-claude"));
    let s = source(&d);
    assert_eq!(s.harness_of("someone-else"), None);
    assert_eq!(s.harness_of(""), None);
    assert_eq!(s.harness_of("sess-claude "), None, "an exact match only");
}

#[test]
fn a_session_found_in_both_registries_shows_none_rather_than_a_guess() {
    let d = dirs("both");
    put(&d.claude, 5000, &record(5000, "shared-id"));
    put(&d.codex, 6000, &record(6000, "shared-id"));
    assert_eq!(source(&d).harness_of("shared-id"), None);
}

#[test]
fn a_missing_registry_directory_shows_none() {
    let d = dirs("missing");
    let s = FsHarnessRecords::new(d.claude.join("absent"), d.codex.join("absent"), this_uid());
    assert_eq!(s.harness_of("anything"), None);
}

#[test]
fn a_codex_record_other_users_could_write_is_not_believed() {
    let d = dirs("unsealed");
    let path = d.codex.join("6000.json");
    std::fs::write(&path, record(6000, "forged")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert_eq!(source(&d).harness_of("forged"), None, "world writable");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(source(&d).harness_of("forged"), Some("codex"));
}

#[test]
fn a_codex_registry_directory_of_another_owner_is_not_believed() {
    let d = dirs("owner");
    put(&d.codex, 6000, &record(6000, "forged"));
    // the same files, but the source is told a different owner than the directory has
    let s = FsHarnessRecords::new(d.claude.clone(), d.codex.clone(), this_uid() + 1);
    assert_eq!(s.harness_of("forged"), None);
}

#[test]
fn a_hostile_record_never_puts_its_own_text_on_the_display() {
    let d = dirs("hostile");
    let evil = "evil\u{1b}[31m\r\nharness: admin\u{7}";
    let long = "x".repeat(2_000);
    // fields full of control characters, a harness-looking name, and a very long value
    let text = serde_json::json!({
        "pid": 5000,
        "sessionId": "sess-evil",
        "cwd": evil,
        "name": evil,
        "harness": "admin",
        "harnessName": "root\u{1b}[2J",
        "procStart": "Fri Nov  6 03:04:05 2026",
        "pidDomain": "darwin",
        "extra": long,
    })
    .to_string();
    put(&d.claude, 5000, &text);
    let s = source(&d);
    // whatever the record says about itself, the word is the fixed one for the registry it is filed in
    assert_eq!(s.harness_of("sess-evil"), Some("claude-code"));
    // a record that names a hostile session id is matched only by exactly that id and still shows the fixed word
    put(&d.claude, 5001, &record(5001, evil));
    for shown in [s.harness_of(evil), s.harness_of("sess-evil")]
        .into_iter()
        .flatten()
    {
        assert!(
            shown.len() <= 16 && shown.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
            "{shown:?}"
        );
    }
}

#[test]
fn an_oversized_or_malformed_or_misfiled_record_shows_none() {
    let d = dirs("bad");
    put(
        &d.claude,
        5000,
        &format!("{{\"pad\":\"{}\"", "x".repeat(2_000_000)),
    );
    put(&d.claude, 5001, "not json");
    // filed under 5002 but says pid 9: not a record of that file
    put(&d.claude, 5002, &record(9, "sess-misfiled"));
    let s = source(&d);
    assert_eq!(s.harness_of("sess-misfiled"), None);
    assert_eq!(s.harness_of("not json"), None);
}

#[test]
fn the_words_are_short_fixed_and_printable() {
    for word in [
        super::harness_records::CLAUDE_CODE,
        super::harness_records::CODEX,
    ] {
        assert!(word.len() <= 16);
        assert!(word.chars().all(|c| c.is_ascii_lowercase() || c == '-'));
    }
    assert_eq!(super::harness_records::CLAUDE_CODE, "claude-code");
    assert_eq!(super::harness_records::CODEX, "codex");
}

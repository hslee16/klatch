//! #1410: the identity evidence level of a member is shown by `who`, the board and the `who` wire answer, and read by
//! nothing else. Identity evidence (who is this session) stays strictly separate from admin authority (the passphrase,
//! #1271), so no admin act, launcher act, rule or refusal may name the level.
//!
//! This reads the non-test source and fails when a file outside the display and wire allowlist names `EvidenceLevel`
//! or reads the level (`.evidence.word()`, `with_evidence`). A later change that wants to gate on the level has to change this list on purpose.

use std::path::{Path, PathBuf};

/// Files that may name the level, and why. Paths are relative to `src/`.
const ALLOWED: &[(&str, &str)] = &[
    ("domain/evidence.rs", "the type"),
    ("domain/mod.rs", "re-export"),
    ("domain/model.rs", "the MemberInfo field"),
    (
        "domain/board/members.rs",
        "who and board rendering, BoardMember field",
    ),
    (
        "gateway/gateway/kind.rs",
        "the one overlay that fills the level",
    ),
    (
        "gateway/gateway/board/members.rs",
        "copies the level to the board member",
    ),
    ("session/methods.rs", "the who wire answer"),
    ("client/records.rs", "the client Member record"),
    ("client/methods.rs", "the client who wrapper"),
    (
        "store/sqlite/api/members.rs",
        "a store builds a member with no evidence",
    ),
    (
        "store/memory_spike.rs",
        "a store builds a member with no evidence",
    ),
];

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// A test-only file: in a `tests` directory, or named for tests.
fn is_test_file(rel: &str) -> bool {
    rel.split('/')
        .any(|part| part == "tests" || part == "test_support")
        || rel.rsplit('/').next().is_some_and(|name| {
            name.contains("test") || name == "conformance.rs" || name == "faulty.rs"
        })
}

/// The source before its `#[cfg(test)]` module, so a test inside a source file does not count.
fn non_test_part(text: &str) -> &str {
    text.find("#[cfg(test)]").map_or(text, |at| &text[..at])
}

#[test]
fn nothing_but_the_display_and_the_wire_names_the_evidence_level() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    let mut offenders = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if is_test_file(&rel) || ALLOWED.iter().any(|(allowed, _)| *allowed == rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let text = non_test_part(&text);
        // other code has harness "evidence" of its own (a session id, a name); only the level's type, its word and
        // its overlay are the level
        if text.contains("EvidenceLevel")
            || text.contains(".evidence.word()")
            || text.contains("with_evidence")
        {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "these files name the evidence level but are not on the display allowlist (identity evidence must stay \
         separate from admin authority, #1410): {offenders:?}"
    );
}

#[test]
fn the_admin_and_launcher_sources_never_name_the_level() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    for file in files {
        let rel = file
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let admin_or_launcher = rel.starts_with("admin/")
            || rel.starts_with("keys/")
            || rel.starts_with("roles")
            || rel == "worker.rs"
            || rel == "run.rs"
            || rel.starts_with("gateway/gateway/workers")
            || rel.starts_with("gateway/gateway/roles")
            || rel.starts_with("gateway/gateway/admin");
        if !admin_or_launcher {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains("EvidenceLevel") && !text.to_lowercase().contains("evidence_level"),
            "{rel} names the evidence level"
        );
    }
}

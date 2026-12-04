//! #1410: the identity evidence level of a member is shown by `who`, the board and the `who` wire answer, and read by
//! nothing else. Identity evidence (who is this session) stays strictly separate from admin authority (the passphrase,
//! #1271), so no admin act, launcher act, rule or refusal may name the level.
//!
//! One narrow exception (#2034, owner decision 2026-12-03): the board classifies a lobby `merged: #N` word as
//! confirmed or as a claim by whether its sender is `credentialed`. That is the display of a lobby word, not an admin
//! or launcher act, and it goes through the single function `is_credentialed` in the gateway's evidence overlay
//! (`gateway/gateway/kind.rs`). The files that may call it are listed in `MERGED_CONFIRMERS`; they never name the
//! level itself, so the first test below still holds for them, and the admin and launcher sources may not call it.
//! #1726 adds one file to the list, `board/feed.rs`: it asks the same function whether the member named `gh-watch` holds
//! a live credential before the board reads that member's feed-room lines (a PR opened, a PR merged) as GitHub's word.
//! That too is board display; nothing there grants a right, and the admin and launcher sources still may not call it.
//!
//! This reads the non-test source and fails when a file outside the display and wire allowlist names `EvidenceLevel`
//! or reads the level (`.evidence.word()`, `with_evidence`). A later change that wants to gate on the level has to change this list on purpose.
//!
//! The same rule covers the harness shown for a member (#1561 item 2): the harness a registry record names is display
//! only, so only the files on `HARNESS_ALLOWED` may name it (`harness_shown`, the overlay, the record source), and no
//! admin, keys, roles, worker or run source may read it for authority.

use std::path::{Path, PathBuf};

/// Names that are the harness display and nothing else (a plain `harness` is used all over klatch for other things).
const HARNESS_TOKENS: &[&str] = &[
    "harness_shown",
    "with_harness_shown",
    "with_harness_records",
    "HarnessRecords",
    "FsHarnessRecords",
];

/// Files that may name the harness display, and why. Paths are relative to `src/`.
const HARNESS_ALLOWED: &[(&str, &str)] = &[
    ("domain/model.rs", "the MemberInfo field"),
    (
        "domain/board/members.rs",
        "who and board rendering, BoardMember field",
    ),
    (
        "gateway/gateway/kind.rs",
        "the one overlay that fills the harness",
    ),
    (
        "gateway/gateway/harness_shown.rs",
        "the record source trait and its builder",
    ),
    ("gateway/gateway.rs", "the source field and its re-export"),
    ("gateway/mod.rs", "re-exports"),
    (
        "gateway/harness_records.rs",
        "the real source: the registry records",
    ),
    (
        "gateway/gateway/board/members.rs",
        "copies the harness to the board member",
    ),
    ("session/methods.rs", "the who wire answer"),
    (
        "member/mod.rs",
        "builds the real source and gives it to the gateways",
    ),
    (
        "store/conformance/members.rs",
        "the store conformance builds a member with no harness",
    ),
    (
        "store/minimal_store.rs",
        "a store builds a member with no harness",
    ),
    (
        "store/sqlite/api/members.rs",
        "a store builds a member with no harness",
    ),
];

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
];

/// The only callers of `is_credentialed`, and why. Paths are relative to `src/`. This is the explicit, narrow allowance
/// of #2034: who may confirm a `merged:` word on the board. Nothing here grants a right; the word only ends a PR on
/// the board display instead of showing it as a claim.
const MERGED_CONFIRMERS: &[(&str, &str)] = &[
    (
        "gateway/gateway/kind.rs",
        "defines it, from the same overlay that fills the level",
    ),
    (
        "gateway/gateway/board/queue.rs",
        "queue: a credentialed member's merged: word shows the PR as merged (item 184)",
    ),
    (
        "gateway/gateway/board/prs.rs",
        "open PRs: a credentialed member's merged: word ends the PR (item 84)",
    ),
    (
        "gateway/gateway/board/feed.rs",
        "feed fold (#1726): a feed line states a GitHub fact on the board only from the member gh-watch while it holds a live credential; display only",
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
        if !admin_or_launcher(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains("EvidenceLevel") && !text.to_lowercase().contains("evidence_level"),
            "{rel} names the evidence level"
        );
    }
}

fn relative(src: &Path, file: &Path) -> String {
    file.strip_prefix(src)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn only_the_board_merged_word_readers_call_is_credentialed() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    let mut offenders = Vec::new();
    let mut seen = Vec::new();
    for file in files {
        let rel = relative(&src, &file);
        if is_test_file(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        if !non_test_part(&text).contains("is_credentialed") {
            continue;
        }
        seen.push(rel.clone());
        if !MERGED_CONFIRMERS.iter().any(|(allowed, _)| *allowed == rel) {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "these files read the credentialed level but are not the board's merged-word readers (#2034): {offenders:?}"
    );
    // the allowance is used as listed: a stale entry would be a loophole waiting to be filled
    for (allowed, _) in MERGED_CONFIRMERS {
        assert!(
            seen.iter().any(|s| s == allowed),
            "{allowed} is on the merged-word allowance but does not call is_credentialed"
        );
    }
}

#[test]
fn the_admin_and_launcher_sources_never_call_is_credentialed() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    for file in files {
        let rel = relative(&src, &file);
        if !admin_or_launcher(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains("is_credentialed"),
            "{rel} reads the credentialed level"
        );
    }
}

/// Where authority lives: the admin acts, keys, roles, the worker launcher and the run source.
fn admin_or_launcher(rel: &str) -> bool {
    rel.starts_with("admin/")
        || rel.starts_with("keys/")
        || rel.starts_with("roles")
        || rel == "worker.rs"
        || rel == "run.rs"
        || rel.starts_with("gateway/gateway/workers")
        || rel.starts_with("gateway/gateway/roles")
        || rel.starts_with("gateway/gateway/admin")
}

fn names_the_harness_display(text: &str) -> bool {
    HARNESS_TOKENS.iter().any(|t| text.contains(t))
}

#[test]
fn nothing_but_the_display_and_the_wire_names_the_harness_shown() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    let mut offenders = Vec::new();
    for file in files {
        let rel = relative(&src, &file);
        if is_test_file(&rel) || HARNESS_ALLOWED.iter().any(|(allowed, _)| *allowed == rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        if names_the_harness_display(non_test_part(&text)) {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "these files name the harness display but are not on its allowlist (the harness a record names is display \
         only and grants nothing, #1561): {offenders:?}"
    );
}

#[test]
fn the_admin_and_launcher_sources_never_name_the_harness_display() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    for file in files {
        let rel = relative(&src, &file);
        if !admin_or_launcher(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !names_the_harness_display(&text),
            "{rel} names the harness display"
        );
    }
}

#[test]
fn the_harness_allowlist_names_only_files_that_exist_and_none_of_authority() {
    // a stale entry would quietly widen the list; an authority file on it would defeat the rule
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (rel, _) in HARNESS_ALLOWED {
        assert!(src.join(rel).is_file(), "{rel} is on the list but missing");
        assert!(!admin_or_launcher(rel), "{rel} is authority code");
    }
}

// #880: the harness a launcher DECLARES for a local worker. It is the launcher's word, not evidence and not the registry
// harness above, and it is display only. Two kinds of name, two lists:
// - the READ names (the member field, the overlay, the reader): only the display, wire and wiring files on
//   `DECLARED_READERS` may name them, and no authority source may, the issuing side included;
// - the WRITE names (the vocabulary type, the policy key the issue writes, the audit word): only the files on
//   `DECLARED_WRITERS`. The issuing side (`worker.rs`, `gateway/gateway/workers.rs`) is the one authority file that may
//   name the write names, because it is where the human's declaration is recorded; it may not read the declaration
//   back (checked below), and it names no read name.

/// Names that read or carry the declaration to a display.
const DECLARED_READ_TOKENS: &[&str] = &[
    "declared_harness",
    "with_declared_harness",
    "declared_harness_of",
];

/// Names that define or record the declaration.
const DECLARED_WRITE_TOKENS: &[&str] = &[
    "DeclaredHarness",
    "DECLARED_HARNESS_PREFIX",
    "declared-harness",
];

/// Files that may name the read names, and why. Paths are relative to `src/`.
const DECLARED_READERS: &[(&str, &str)] = &[
    ("domain/model.rs", "the MemberInfo field"),
    ("domain/mod.rs", "the module declaration"),
    (
        "domain/board/members.rs",
        "who and board rendering, BoardMember field",
    ),
    (
        "gateway/gateway/kind.rs",
        "the one overlay that fills it, from the policy row, for a live credential only",
    ),
    (
        "gateway/gateway/board/members.rs",
        "calls the overlay and copies the word to the board member",
    ),
    ("session/methods.rs", "the who wire answer"),
    ("client/records.rs", "the client Member record"),
    ("client/methods.rs", "the client who wrapper"),
    (
        "store/minimal_store.rs",
        "a store builds a member with no declaration",
    ),
    (
        "store/conformance/members.rs",
        "the store conformance builds a member with no declaration",
    ),
    (
        "store/sqlite/api/members.rs",
        "a store builds a member with no declaration",
    ),
];

/// Files that may name the write names, and why. Paths are relative to `src/`.
const DECLARED_WRITERS: &[(&str, &str)] = &[
    ("domain/declared_harness.rs", "the closed vocabulary"),
    ("domain/mod.rs", "re-export"),
    (
        "gateway/gateway/workers.rs",
        "the issue records the human's declaration with the credential",
    ),
    (
        "worker.rs",
        "`klatch worker issue --harness`: the human's declaration",
    ),
    (
        "gateway/gateway/kind.rs",
        "the overlay parses the stored word against the vocabulary",
    ),
];

/// The issuing side: the only authority files that may name the write names (never the read names).
const DECLARED_ISSUERS: &[&str] = &["worker.rs", "gateway/gateway/workers.rs"];

fn names_any(text: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|t| text.contains(t))
}

#[test]
fn nothing_but_the_display_and_the_wire_names_the_declared_harness() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    let mut offenders = Vec::new();
    for file in files {
        let rel = relative(&src, &file);
        if is_test_file(&rel) || DECLARED_READERS.iter().any(|(allowed, _)| *allowed == rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        if names_any(non_test_part(&text), DECLARED_READ_TOKENS) {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "these files name the declared harness but are not on its display allowlist (it is the launcher's word, \
         display only, and grants nothing, #880): {offenders:?}"
    );
}

#[test]
fn only_the_vocabulary_and_the_issuing_side_name_how_it_is_written() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    let mut offenders = Vec::new();
    for file in files {
        let rel = relative(&src, &file);
        if is_test_file(&rel) || DECLARED_WRITERS.iter().any(|(allowed, _)| *allowed == rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        if names_any(non_test_part(&text), DECLARED_WRITE_TOKENS) {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "these files name how the declared harness is recorded but are not on the writer list (#880): {offenders:?}"
    );
}

#[test]
fn no_authority_source_reads_the_declared_harness_and_only_the_issuer_names_the_write_side() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    for file in files {
        let rel = relative(&src, &file);
        if !admin_or_launcher(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !names_any(&text, DECLARED_READ_TOKENS),
            "{rel} names the declared harness a display reads"
        );
        if DECLARED_ISSUERS.contains(&rel.as_str()) {
            // the issuing side records the declaration and never reads it back
            for read in [".policy_get(", ".policy_list(", "harness_shown"] {
                assert!(
                    !non_test_part(&text).contains(read),
                    "{rel} (the issuer) reads state with {read}"
                );
            }
        } else {
            assert!(
                !names_any(&text, DECLARED_WRITE_TOKENS),
                "{rel} is authority code and names the declared harness"
            );
        }
    }
}

#[test]
fn the_declared_allowlists_name_only_files_that_exist_and_no_authority_but_the_issuer() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (rel, _) in DECLARED_READERS {
        assert!(src.join(rel).is_file(), "{rel} is on the list but missing");
        assert!(!admin_or_launcher(rel), "{rel} is authority code");
    }
    for (rel, _) in DECLARED_WRITERS {
        assert!(src.join(rel).is_file(), "{rel} is on the list but missing");
        assert!(
            !admin_or_launcher(rel) || DECLARED_ISSUERS.contains(rel),
            "{rel} is authority code and not the issuer"
        );
    }
    for rel in DECLARED_ISSUERS {
        assert!(
            DECLARED_WRITERS.iter().any(|(w, _)| w == rel),
            "{rel} is an issuer but not on the writer list"
        );
    }
}

//! The reviewer pack (#167, research/security-review-pack.md) cannot rot: every file path it cites exists, every
//! function, test or constant it names in a table row is defined in the file that row cites, every such row says
//! whether it was read in code or taken from a doc, and the pack keeps the sections a reviewer needs.
//!
//! This is a document test only. It checks that what the pack points at is still there, not that what the pack says
//! about it is still true; the reviewer reads the code.

use std::path::{Path, PathBuf};

const PACK: &str = "research/security-review-pack.md";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The backticked spans of one line, in order.
fn ticks(line: &str) -> Vec<String> {
    line.split('`')
        .enumerate()
        .filter(|(i, s)| i % 2 == 1 && !s.is_empty())
        .map(|(_, s)| s.to_string())
        .collect()
}

const ROOTS: [&str; 6] = [
    "proto/",
    "research/",
    "design/",
    "release/",
    "clients/",
    ".github/",
];

/// A span that names a file or directory of the repository: under a known top-level directory, or a top-level
/// document such as `SECURITY.md`.
fn is_repo_path(span: &str) -> bool {
    if span.contains(' ') || span.contains('*') || span.contains('<') {
        return false;
    }
    ROOTS.iter().any(|r| span.starts_with(r)) || (!span.contains('/') && span.ends_with(".md"))
}

fn is_identifier(span: &str) -> bool {
    span.len() >= 3
        && span.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && span.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `file` defines `name` as a function, constant, struct, enum, static or type.
fn defines(file: &str, name: &str) -> bool {
    ["fn", "const", "struct", "enum", "static", "type", "trait"]
        .iter()
        .any(|kw| {
            let needle = format!("{kw} {name}");
            file.match_indices(&needle).any(|(at, _)| {
                let before_ok = at == 0 || !file.as_bytes()[at - 1].is_ascii_alphanumeric();
                let after = file[at + needle.len()..].chars().next();
                let after_ok = after.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
                before_ok && after_ok
            })
        })
}

/// Every problem the pack text has; empty when it is sound.
fn problems(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if text.contains('\u{2014}') {
        out.push("the pack contains an em dash".to_string());
    }
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        let spans = ticks(line);
        for span in spans.iter().filter(|s| is_repo_path(s)) {
            if !root().join(span).exists() {
                out.push(format!("line {n}: the path `{span}` does not exist"));
            }
        }
        if !line.starts_with("| `") {
            continue;
        }
        // a table row that opens with a path: every identifier in it must be defined there, and the row says its basis
        let Some(first) = spans.first() else { continue };
        if !is_repo_path(first) {
            out.push(format!(
                "line {n}: a row must open with a file path, not `{first}`"
            ));
            continue;
        }
        if !line.contains("read in code") && !line.contains("taken from") {
            out.push(format!(
                "line {n}: the row for `{first}` says neither 'read in code' nor 'taken from' a doc"
            ));
        }
        let Ok(file) = std::fs::read_to_string(root().join(first)) else {
            continue; // a directory, or a missing file already reported above
        };
        for span in spans[1..].iter().filter(|s| is_identifier(s)) {
            if !defines(&file, span) {
                out.push(format!("line {n}: `{span}` is not defined in `{first}`"));
            }
        }
    }
    out
}

#[test]
fn the_reviewer_pack_cites_only_files_and_names_that_exist() {
    let found = problems(&read(PACK));
    assert!(
        found.is_empty(),
        "the reviewer pack has rotted:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_checker_catches_a_missing_path_a_missing_name_a_missing_basis_and_an_em_dash() {
    let planted = "\
see `proto/klatch/src/keys/no_such_file.rs` here\n\
| `proto/klatch/src/keys/key.rs` | `generate`, `no_such_function` | read in code |\n\
| `proto/klatch/src/keys/key.rs` | `generate` | nothing said |\n\
| `not a path` | `generate` | read in code |\n\
a dash \u{2014} here\n";
    let found = problems(planted).join("\n");
    assert!(found.contains("no_such_file.rs` does not exist"), "{found}");
    assert!(
        found.contains("`no_such_function` is not defined"),
        "{found}"
    );
    assert!(
        found.contains("says neither 'read in code' nor 'taken from'"),
        "{found}"
    );
    assert!(
        found.contains("a row must open with a file path"),
        "{found}"
    );
    assert!(found.contains("em dash"), "{found}");
    assert!(!found.contains("`generate` is not defined"), "{found}");
}

#[test]
fn the_pack_keeps_the_sections_and_the_tickets_a_reviewer_needs() {
    let text = read(PACK);
    for heading in [
        "## Status of this pack",
        "## What the reviewer is asked to do",
        "## Threat model summary",
        "## Cryptographic and key-handling call sites",
        "## Tests that cover tamper, wrong key, rotation, downgrade, replay and fuzzing",
        "## Known open limits",
        "## Out of scope",
        "## Build and run the tests",
        "## Questions for the reviewer",
    ] {
        assert!(
            text.lines().any(|l| l == heading),
            "missing heading: {heading}"
        );
    }
    for ticket in [
        "#152", "#167", "#371", "#1261", "#1581", "#2198", "#2219", "#1061", "#438",
    ] {
        assert!(text.contains(ticket), "the pack does not mention {ticket}");
    }
    let rows = text.lines().filter(|l| l.starts_with("| `proto/")).count();
    assert!(rows >= 40, "only {rows} cited rows: the pack was cut down");
    assert!(
        text.contains("Nobody outside this project has reviewed"),
        "the pack must say it is not a review"
    );
}

#[test]
fn the_pack_covers_the_surfaces_added_since_its_first_version() {
    // #167 refresh (2026-12-14): seats, delivery tracking, questions, the wake paths, the crypto inventory and the
    // three questions the owner asked the reviewer to be given
    let text = read(PACK);
    assert!(
        text.lines()
            .any(|l| l == "## Seats, delivery tracking, questions and the wake paths"),
        "missing the section for the surfaces added since the first pack"
    );
    for cited in [
        "proto/klatch/src/domain/seat.rs",
        "proto/klatch/src/store/sqlite/seats.rs",
        "proto/klatch/src/member/seat.rs",
        "proto/klatch/src/gateway/gateway/delivery_retry.rs",
        "proto/klatch/src/store/sqlite/delivery.rs",
        "proto/klatch/src/domain/questions.rs",
        "proto/klatch-server/src/channel.rs",
        "proto/klatch/tests/security_md_crypto_inventory.rs",
        "proto/klatch/tests/security_md_same_user_custody.rs",
    ] {
        assert!(
            text.contains(&format!("`{cited}`")),
            "the pack does not cite {cited}"
        );
    }
    for ticket in [
        "#2289", "#2771", "#2815", "#2811", "#2810", "#2832", "#2838", "#2834", "#2344", "#2502",
    ] {
        assert!(text.contains(ticket), "the pack does not mention {ticket}");
    }
    // the questions section carries the three the owner named
    let questions = text
        .split("## Questions for the reviewer")
        .nth(1)
        .expect("the questions section");
    for word in ["replay", "takeover", "post-quantum"] {
        assert!(
            questions.to_lowercase().contains(word),
            "the questions do not raise {word}"
        );
    }
}

#[test]
fn the_pack_states_the_store_schema_version_the_code_has() {
    // a number that moves with every migration is the first thing in a pack to go stale
    let versioning = read("VERSIONING.md");
    let current = versioning
        .lines()
        .find_map(|l| l.strip_prefix("Store schema version: "))
        .expect("VERSIONING.md states the store schema version")
        .trim()
        .to_string();
    let text = read(PACK);
    assert!(
        text.contains(&format!("store schema {current}")),
        "the pack must say `store schema {current}` (VERSIONING.md); refresh it with the schema"
    );
}

#[test]
fn the_pack_names_every_source_file_that_calls_a_crypto_library() {
    // the call-site table must not miss a file: every non-test source file that uses one of these crates is cited
    let text = read(PACK);
    let needles = [
        "argon2::",
        "chacha20poly1305::",
        "sha2::",
        "subtle::",
        "getrandom::",
        "hmac::",
        "rustls::",
        "ring::",
        "sqlcipher_export",
        "PRAGMA key",
        "pragma_update(None, \"key\"",
        "pragma_update(None, \"rekey\"",
    ];
    let mut missing = Vec::new();
    for crate_dir in ["proto/klatch/src", "proto/klatch-server/src"] {
        walk(&root().join(crate_dir), &mut |path| {
            let rel = path
                .strip_prefix(root())
                .unwrap()
                .to_string_lossy()
                .to_string();
            let name = rel.rsplit('/').next().unwrap_or("");
            let is_test = rel.contains("/tests/")
                || name.ends_with("_tests.rs")
                || name == "tests.rs"
                || rel.contains("/kani_proofs/")
                || rel.contains("/jev/")
                || rel.contains("/shuttle_tests");
            if is_test || !rel.ends_with(".rs") {
                return;
            }
            let body = std::fs::read_to_string(path).unwrap_or_default();
            let uses = body
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .any(|l| needles.iter().any(|n| mentions(l, n)));
            if uses && !text.contains(&format!("`{rel}`")) {
                missing.push(rel);
            }
        });
    }
    assert!(
        missing.is_empty(),
        "these files call a crypto library and are not in the reviewer pack: {missing:?}"
    );
}

/// Whether `line` contains `needle` not glued to a longer name before it (so `String::` is not `ring::`).
fn mentions(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(at, _)| {
        at == 0
            || !(line.as_bytes()[at - 1].is_ascii_alphanumeric() || line.as_bytes()[at - 1] == b'_')
    })
}

fn walk(dir: &Path, f: &mut dyn FnMut(&Path)) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, f);
        } else {
            f(&p);
        }
    }
}

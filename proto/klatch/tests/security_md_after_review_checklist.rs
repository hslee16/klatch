//! The checklist for the final SECURITY.md (#438, research/security-md-after-review-checklist.md) cannot rot: every
//! phrase it quotes from SECURITY.md (written `SECURITY.md: phrase`) is still in SECURITY.md, every file path it cites
//! exists, and SECURITY.md keeps the heading the release notes read.
//!
//! This is a document test only. It checks that what the checklist points at is still there, not that the checklist
//! says the right thing; the owner decides that.

use std::path::{Path, PathBuf};

const CHECKLIST: &str = "research/security-md-after-review-checklist.md";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Every run of whitespace collapsed to one space, so a quoted phrase may wrap across lines.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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

fn is_repo_path(span: &str) -> bool {
    if span.contains(' ') || span.contains('*') || span.contains('<') {
        return false;
    }
    ROOTS.iter().any(|r| span.starts_with(r)) || (!span.contains('/') && span.ends_with(".md"))
}

/// Every problem the checklist text has against `security` (the text of SECURITY.md); empty when sound.
fn problems(text: &str, security: &str) -> Vec<String> {
    let mut out = Vec::new();
    if text.contains('\u{2014}') {
        out.push("the checklist contains an em dash".to_string());
    }
    let security = squash(security);
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        for span in ticks(line) {
            if let Some(phrase) = span.strip_prefix("SECURITY.md: ") {
                if !security.contains(&squash(phrase)) {
                    out.push(format!("line {n}: SECURITY.md no longer has `{phrase}`"));
                }
            } else if is_repo_path(&span) && !root().join(&span).exists() {
                out.push(format!("line {n}: the path `{span}` does not exist"));
            }
        }
    }
    out
}

#[test]
fn the_checklist_quotes_only_text_that_is_in_security_md_and_cites_only_files_that_exist() {
    let security = read("SECURITY.md");
    // release/release-notes.sh reads the bullets of this exact heading and stops without it
    assert!(
        security
            .lines()
            .any(|l| l.starts_with("## What is not protected")),
        "SECURITY.md lost the heading the release notes read"
    );
    let found = problems(&read(CHECKLIST), &security);
    assert!(
        found.is_empty(),
        "the checklist has rotted:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_checker_catches_a_quote_that_is_gone_a_missing_path_and_an_em_dash() {
    let planted = "\
quote `SECURITY.md: a sentence nobody ever wrote in this file`\n\
quote `SECURITY.md: ## Reporting a problem`\n\
path `proto/klatch/tests/no_such_file.rs` and `README.md`\n\
a dash \u{2014} here\n";
    let found = problems(planted, &read("SECURITY.md")).join("\n");
    assert!(
        found.contains("no longer has `a sentence nobody ever wrote"),
        "{found}"
    );
    assert!(found.contains("no_such_file.rs` does not exist"), "{found}");
    assert!(found.contains("em dash"), "{found}");
    assert!(!found.contains("## Reporting a problem"), "{found}");
    assert!(!found.contains("`README.md` does not exist"), "{found}");
}

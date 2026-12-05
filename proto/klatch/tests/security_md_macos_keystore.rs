//! What SECURITY.md says about how klatch reaches the macOS Keychain cannot drift from the code (#2266). The code
//! calls the Security framework in process (the `security-framework` crate), so there is no child process and no
//! command line to read. If someone changes the code to start the `security` tool, or the document to say klatch
//! does, this fails until the two agree. A document test only: it checks the text and the source agree.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// Source lines (comments dropped) that start the macOS `security` tool or hand it a keychain verb. This file is
/// under `tests/`, not `src/`, so its own needles are not scanned.
fn security_spawns() -> Vec<String> {
    let mut files = Vec::new();
    rust_files(&root().join("proto/klatch/src"), &mut files);
    let mut hits = Vec::new();
    for f in files {
        for (i, line) in std::fs::read_to_string(&f).unwrap().lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            let starts = code.contains("Command::new(\"security\")")
                || code.contains("\"/usr/bin/security\"")
                || code.contains("-generic-password\"");
            if starts {
                hits.push(format!("{}:{}", f.display(), i + 1));
            }
        }
    }
    hits
}

/// The sentence of SECURITY.md that lists the programs klatch starts.
fn programs_sentence(doc: &str) -> String {
    let flat = squash(doc);
    let at = flat
        .find("starts only")
        .expect("SECURITY.md lists the programs klatch starts");
    let rest = &flat[at..];
    let end = rest
        .find("under \"Channel-safety")
        .expect("end of the sentence");
    rest[..end].to_string()
}

#[test]
fn the_document_names_the_security_tool_only_if_the_code_starts_it() {
    let spawns = security_spawns();
    let doc_says = programs_sentence(&read("SECURITY.md")).contains("`security`");
    assert_eq!(
        doc_says,
        !spawns.is_empty(),
        "SECURITY.md says klatch starts `security`: {doc_says}; the code starts it at: {spawns:?}"
    );
}

#[test]
fn the_in_process_keychain_is_stated_with_what_it_means_for_the_command_line() {
    let macos = read("proto/klatch/src/keys/macos.rs");
    assert!(
        macos.contains("security_framework::passwords"),
        "macos.rs no longer uses the crate"
    );
    let in_process = security_spawns().is_empty();
    let doc = squash(&read("SECURITY.md"));
    let states = doc.contains("in process, through the `security-framework` crate")
        && doc.contains("no child process and no command line");
    assert_eq!(
        states, in_process,
        "SECURITY.md must state the in-process Keychain access (no child process, no command line) exactly while \
         the code starts no `security` tool"
    );
}

#[test]
fn the_pack_does_not_repeat_the_old_claim() {
    let pack = squash(&read("research/security-review-pack.md"));
    let code_starts = !security_spawns().is_empty();
    let old = pack.contains("the document names a `security` tool");
    assert_eq!(
        old, code_starts,
        "the pack's question 8 must match the code"
    );
}

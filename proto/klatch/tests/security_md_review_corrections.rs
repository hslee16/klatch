//! The corrections from the Opus review of 2026-12-14 (#2859) stay corrected: SECURITY.md and the review pack must not
//! bring back a sentence the review found false (#2853 the bundle holds the store key, #2854 a typed name equal to a
//! credentialed member's is renamed and gets no standing, #2855 the channel push carries short message text, memory
//! wiping is best effort). A document test only, one table per document (#3109): each row is a sentence that is gone and
//! must stay gone. That a corrected sentence is present is not checked here: a reviewer reading the diff sees that, and
//! a presence check only fails when the text is reworded.

use std::path::{Path, PathBuf};

fn read(rel: &str) -> String {
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A document and the sentences found false in it, which must not come back.
const GONE: &[(&str, &[&str])] = &[
    (
        "SECURITY.md",
        &[
            "A typed name gets the member's role, clearance and sealed-label keys, even when",
            "unless the member holds a worker key bundle",
            "which stays encrypted everywhere but the reading agent's context",
            "it is wiped from memory when dropped",
        ],
    ),
    (
        "research/security-review-pack.md",
        &[
            "unless the member holds a worker key bundle",
            "and a typed cleared name gets them, #2854",
            "newest sender's name, never message text",
            "a sealed label's key is held only by members cleared for it)",
            "wiped from memory when dropped",
        ],
    ),
];

#[test]
fn a_sentence_the_review_found_false_does_not_come_back() {
    for (doc, sentences) in GONE {
        let text = flat(&read(doc));
        for s in *sentences {
            assert!(!text.contains(s), "{doc}: the false sentence is back: {s}");
        }
    }
}

#[test]
fn the_crypto_inventory_files_openssh_under_public_key() {
    let doc = read("SECURITY.md");
    let row = doc
        .lines()
        .find(|l| l.starts_with('|') && l.contains("OpenSSH"))
        .expect("no OpenSSH row in the inventory");
    assert!(row.contains("public-key"), "{row}");
}

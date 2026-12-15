//! The customer facing "Post-quantum readiness" section of SECURITY.md (#2837) stays factual and checkable. It must
//! exist, link the cryptographic inventory, name the hybrid key exchange gate (#2834) and the epic (#2838), name the
//! symmetric primitives the store uses, and never use a claim word (certified, compliant with, and so on). A document
//! test only.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn section() -> String {
    let doc = std::fs::read_to_string(root().join("SECURITY.md")).expect("SECURITY.md");
    let s = doc
        .split("\n## ")
        .find(|s| s.starts_with("Post-quantum readiness"))
        .expect("SECURITY.md has no section \"Post-quantum readiness\" (#2837)");
    s.to_string()
}

#[test]
fn the_section_links_the_inventory() {
    let s = section();
    assert!(
        s.contains("(#cryptographic-inventory-and-agility)"),
        "the section must link the inventory by anchor"
    );
}

#[test]
fn the_section_names_the_gate_the_epic_and_the_store_primitives() {
    let s = section();
    for needle in [
        "#2834",
        "#2838",
        "X25519MLKEM768",
        "SQLCipher",
        "AES-256",
        "Argon2id",
        "ChaCha20-Poly1305",
        "SHA-256",
        "CNSA 2.0",
        "NIST IR 8547",
        "remote transport",
    ] {
        assert!(s.contains(needle), "the section lacks {needle:?}");
    }
}

#[test]
fn the_section_makes_no_claim_of_compliance() {
    let s = section().to_lowercase();
    for word in [
        "certified",
        "certification",
        "compliant with",
        "complies with",
        "quantum-safe",
        "quantum safe",
        "quantum-proof",
        "guarantee",
        "fips validated",
        "fips-validated",
    ] {
        // The words may appear only in a negation such as "does not make klatch quantum safe"; those lines
        // contain "not " or "no ".
        for line in s.lines().filter(|l| l.contains(word)) {
            assert!(
                line.contains("not ") || line.contains(" no ") || line.contains("never"),
                "claim word {word:?} in a non-negated line: {line}"
            );
        }
    }
}

#[test]
fn the_section_has_no_em_dash() {
    assert!(!section().contains('\u{2014}'));
}

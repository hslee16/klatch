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

/// What the section must keep: the link to the inventory, the gate, the epic and the primitives.
const NEEDED: [&str; 12] = [
    "(#cryptographic-inventory-and-agility)",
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
];

/// Claim words; each may appear only in a line that negates it ("does not make klatch quantum safe").
const CLAIMS: [&str; 10] = [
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
];

#[test]
fn the_section_keeps_its_facts_and_makes_no_claim_of_compliance() {
    let s = section();
    let mut bad: Vec<String> = NEEDED
        .iter()
        .filter(|n| !s.contains(**n))
        .map(|n| format!("the section lacks {n:?}"))
        .collect();
    let lower = s.to_lowercase();
    for word in CLAIMS {
        for line in lower.lines().filter(|l| l.contains(word)) {
            if !(line.contains("not ") || line.contains(" no ") || line.contains("never")) {
                bad.push(format!("claim word {word:?} in a non-negated line: {line}"));
            }
        }
    }
    if s.contains('\u{2014}') {
        bad.push("the section has an em dash".to_string());
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

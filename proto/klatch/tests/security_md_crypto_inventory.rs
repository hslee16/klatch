//! The cryptographic inventory in SECURITY.md cannot drift from the dependency tree (#2832). The section
//! "Cryptographic inventory and agility" holds one table, one row per primitive, with a fixed column for the kind
//! (`symmetric`, `hash` or `public-key`). This fails when a public-key crate is in Cargo.lock and no row names it,
//! when a row names a crate that is no longer in Cargo.lock, when a kind is not one of the three, or when a row is
//! filed under a kind that contradicts what its crate does. The table is shaped to be parsed (ticket #2833 builds the
//! guard on the same shape). A document test only: it checks the text and the lock file agree.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Crates whose job is public-key cryptography (signatures, key exchange, certificates, trust anchors). Any of these
/// in Cargo.lock needs a row in the inventory. Extend it when a new family of crate could enter the tree.
const PUBLIC_KEY_CRATES: &[&str] = &[
    "ring",
    "rustls",
    "rustls-webpki",
    "webpki-roots",
    "webpki-root-certs",
    "rustls-platform-verifier",
    "ureq",
    "rcgen",
    "x509-parser",
    "aws-lc-rs",
    "aws-lc-sys",
    "native-tls",
    "rsa",
    "p256",
    "p384",
    "k256",
    "ecdsa",
    "elliptic-curve",
    "ed25519",
    "ed25519-dalek",
    "curve25519-dalek",
    "x25519-dalek",
    "ml-kem",
    "ml-dsa",
    "pqcrypto-kyber",
];

/// Crates that are symmetric or hash primitives klatch calls directly; each needs a row too.
const OTHER_PRIMITIVE_CRATES: &[&str] = &[
    "argon2",
    "chacha20poly1305",
    "sha2",
    "hmac",
    "sqlcipher-src",
    "openssl-src",
];

const KINDS: &[&str] = &["symmetric", "hash", "public-key"];

struct Row {
    primitive: String,
    krate: String,
    kind: String,
}

fn lock_crates() -> BTreeSet<String> {
    read("proto/Cargo.lock")
        .lines()
        .filter_map(|l| {
            l.strip_prefix("name = \"")?
                .strip_suffix('"')
                .map(str::to_string)
        })
        .collect()
}

/// The rows of the table under the inventory heading: `| Primitive | Crate | Kind | Where | Agility |`.
fn rows() -> Vec<Row> {
    let doc = read("SECURITY.md");
    let section = doc
        .split("\n## ")
        .find(|s| s.starts_with("Cryptographic inventory and agility"))
        .expect("SECURITY.md has no section \"Cryptographic inventory and agility\"");
    let mut out = Vec::new();
    for line in section.lines().filter(|l| l.starts_with('|')) {
        let cells: Vec<&str> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if cells.first() == Some(&"Primitive")
            || cells
                .iter()
                .all(|c| c.chars().all(|ch| ch == '-' || ch == ':'))
        {
            continue;
        }
        assert_eq!(cells.len(), 5, "a row has five columns: {line}");
        out.push(Row {
            primitive: cells[0].to_string(),
            krate: cells[1].trim_matches('`').to_string(),
            kind: cells[2].to_string(),
        });
    }
    out
}

#[test]
fn every_kind_is_one_of_the_three() {
    let rows = rows();
    assert!(rows.len() >= 10, "the inventory has {} rows", rows.len());
    for r in &rows {
        assert!(
            KINDS.contains(&r.kind.as_str()),
            "row {:?} has kind {:?}",
            r.primitive,
            r.kind
        );
    }
}

#[test]
fn every_public_key_crate_in_the_lock_has_a_public_key_row() {
    let lock = lock_crates();
    let rows = rows();
    for c in PUBLIC_KEY_CRATES.iter().filter(|c| lock.contains(**c)) {
        let named = rows.iter().any(|r| r.krate == *c && r.kind == "public-key");
        assert!(
            named,
            "{c} is in Cargo.lock and is public-key cryptography, but no public-key row names it"
        );
    }
}

#[test]
fn every_primitive_crate_in_the_lock_has_a_row() {
    let lock = lock_crates();
    let rows = rows();
    for c in OTHER_PRIMITIVE_CRATES.iter().filter(|c| lock.contains(**c)) {
        assert!(
            rows.iter().any(|r| r.krate == *c),
            "{c} is in Cargo.lock but no row names it"
        );
    }
}

#[test]
fn no_row_names_a_crate_the_lock_does_not_have() {
    let lock = lock_crates();
    for r in rows() {
        if r.krate != "-" {
            assert!(
                lock.contains(&r.krate),
                "row {:?} names {:?}, which is not in Cargo.lock",
                r.primitive,
                r.krate
            );
        }
    }
}

#[test]
fn a_symmetric_or_hash_crate_is_never_filed_as_public_key() {
    for r in rows() {
        let secret_key_crate =
            OTHER_PRIMITIVE_CRATES.contains(&r.krate.as_str()) || r.krate == "blake2";
        assert!(
            !(secret_key_crate && r.kind == "public-key"),
            "row {:?}: {} is not public-key",
            r.primitive,
            r.krate
        );
    }
}

#[test]
fn the_release_chain_rows_are_present() {
    let text = rows()
        .iter()
        .map(|r| r.primitive.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n");
    for needle in [
        "sha256sums",
        "cosign",
        "attestation",
        "cyclonedx",
        "sqlcipher",
        "argon2id",
        "chacha20",
        "jev",
    ] {
        assert!(text.contains(needle), "no row mentions {needle}");
    }
}

fn lock_version(name: &str) -> String {
    let lock = read("proto/Cargo.lock");
    let at = lock
        .find(&format!("name = \"{name}\"\nversion = \""))
        .unwrap_or_else(|| panic!("{name} is not in Cargo.lock"));
    let rest = &lock[at..];
    let v = rest.split("version = \"").nth(1).expect("version line");
    v.split('"').next().expect("version value").to_string()
}

/// The text of the "Jev client key exchange" subsection (#2835), inside the inventory section.
fn jev_subsection() -> String {
    let doc = read("SECURITY.md");
    let section = doc
        .split("\n## ")
        .find(|s| s.starts_with("Cryptographic inventory and agility"))
        .expect("inventory section");
    let sub = section
        .split("\n### ")
        .find(|s| s.starts_with("Jev client key exchange"))
        .expect("the inventory section has no subsection \"Jev client key exchange\" (#2835)");
    sub.split("\n### ").next().unwrap_or(sub).to_string()
}

#[test]
fn the_jev_key_exchange_subsection_names_the_locked_versions() {
    let sub = jev_subsection();
    for krate in ["ureq", "rustls", "ring"] {
        let v = lock_version(krate);
        assert!(
            sub.contains(&format!("{krate} {v}")),
            "the Jev subsection must name {krate} {v} (the version in Cargo.lock), so it goes stale loudly"
        );
    }
}

#[test]
fn the_jev_key_exchange_subsection_records_the_finding_and_the_upgrade_condition() {
    let sub = jev_subsection();
    for needle in [
        "X25519MLKEM768",
        "aws-lc-rs",
        "harvest-now-decrypt-later",
        "X25519, secp256r1, secp384r1",
        "Upgrade when",
        "#2835",
    ] {
        assert!(sub.contains(needle), "the Jev subsection lacks {needle:?}");
    }
}

#[test]
fn the_jev_subsection_claim_matches_the_dependency_tree() {
    // The finding says the client uses the ring provider only. If aws-lc-rs ever enters the lock, the finding
    // is stale and must be rewritten (the client may then negotiate a hybrid group).
    let lock = lock_crates();
    assert!(
        !lock.contains("aws-lc-rs"),
        "aws-lc-rs is in Cargo.lock: re-check and rewrite the \"Jev client key exchange\" subsection (#2835)"
    );
}

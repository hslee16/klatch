//! The corrections from the Opus review of 2026-12-14 (#2859) stay in SECURITY.md and the review pack. Each is a
//! plain statement of a known limit or of its fix (#2853 the bundle holds the store key, #2854 a typed name equal to a
//! credentialed member's is renamed and gets no standing, #2855 the channel push carries short message text). A document test only: it checks
//! that the sentences are present and that the sentences found false are gone.

use std::path::{Path, PathBuf};

fn read(rel: &str) -> String {
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn security_md_says_the_bundle_holds_the_store_key() {
    let doc = flat(&read("SECURITY.md"));
    assert!(
        doc.contains("A worker key bundle contains the store key"),
        "R1 sentence missing"
    );
    assert!(doc.contains("#2853"), "R1 ticket missing");
}

#[test]
fn security_md_says_a_typed_name_of_a_credentialed_member_is_renamed_and_gets_no_standing() {
    let doc = flat(&read("SECURITY.md"));
    assert!(
        doc.contains("A typed name that equals the name of a member who holds a credential is accepted but renamed"),
        "the rename sentence is missing"
    );
    assert!(doc.contains("no role, clearance or sealed-label keys"));
    assert!(doc.contains("#2854"));
    assert!(
        !doc.contains(
            "A typed name gets the member's role, clearance and sealed-label keys, even when"
        ),
        "the old limit is back"
    );
    assert!(
        !doc.contains("unless the member holds a worker key bundle"),
        "false sentence is back"
    );
    // a typed name with no credential still gets what the human gave that name, and the text says so
    assert!(doc.contains(
        "A typed name that no credential holds still gets the role, clearance and sealed-label keys"
    ));
}

#[test]
fn security_md_no_longer_says_a_sealed_label_stays_encrypted_from_a_hostile_process() {
    let doc = flat(&read("SECURITY.md"));
    assert!(!doc.contains("which stays encrypted everywhere but the reading agent's context"));
    assert!(doc.contains("label keys sit beside the store key"));
    assert!(
        doc.contains("a typed name equal to a credentialed member's is renamed and gets none"),
        "the dm sentence does not say the rename"
    );
}

#[test]
fn security_md_says_the_channel_push_can_carry_short_text() {
    let doc = flat(&read("SECURITY.md"));
    assert!(doc.contains("channel push can carry the text of one short message"));
    assert!(doc.contains("#2855"));
}

#[test]
fn security_md_says_memory_wiping_is_best_effort() {
    let doc = flat(&read("SECURITY.md"));
    assert!(!doc.contains("it is wiped from memory when dropped"));
    assert!(doc.contains("best effort"));
}

#[test]
fn the_crypto_inventory_lists_openssh() {
    let doc = read("SECURITY.md");
    let row = doc
        .lines()
        .find(|l| l.starts_with('|') && l.contains("OpenSSH"))
        .expect("no OpenSSH row in the inventory");
    assert!(row.contains("public-key"), "{row}");
}

#[test]
fn the_pack_carries_the_same_corrections() {
    let pack = flat(&read("research/security-review-pack.md"));
    assert!(pack.contains("A worker key bundle contains the store key"));
    assert!(pack.contains("#2853") && pack.contains("#2854") && pack.contains("#2855"));
    assert!(!pack.contains("unless the member holds a worker key bundle"));
    assert!(!pack.contains("and a typed cleared name gets them, #2854"));
    assert!(pack.contains("is renamed and gets no role, clearance or sealed-label keys"));
    assert!(!pack.contains("newest sender's name, never message text"));
    assert!(!pack.contains("a sealed label's key is held only by members cleared for it)"));
    assert!(!pack.contains("wiped from memory when dropped"));
    assert!(pack.contains("OpenSSH"));
}

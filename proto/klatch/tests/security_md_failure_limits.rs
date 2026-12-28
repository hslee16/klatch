//! What SECURITY.md says about the failure limits and about the text a command is given cannot drift from the code
//! (#2262). The document test reads the constants and the SQL out of the source files and checks the phrases that
//! state them, so changing a constant, or sealing what is stored in the clear today, fails here until SECURITY.md is
//! brought into line. A document test only: it checks the text and the source agree, not that either is right.

use std::path::{Path, PathBuf};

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

/// The number a `const NAME: type = N;` line of `source` gives (`pub` or not).
fn constant(source: &str, name: &str) -> i64 {
    let needle = format!("const {name}:");
    let line = source
        .lines()
        .find(|l| l.contains(&needle))
        .unwrap_or_else(|| panic!("no `{needle}` in the source"));
    let value = line.split('=').nth(1).expect("an `=`").trim();
    value
        .trim_end_matches(';')
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("`{line}` is not a plain number"))
}

fn word(n: i64) -> &'static str {
    match n {
        1 => "one",
        2 => "two",
        3 => "three",
        4 => "four",
        5 => "five",
        _ => {
            panic!("the free attempts are now {n}: say it in words in this test and in SECURITY.md")
        }
    }
}

/// The schedule as SECURITY.md words it, taken from the constants of `proof/limit.rs`.
fn schedule() -> String {
    let limit = read("proto/klatch/src/proof/limit.rs");
    let free = constant(&limit, "FREE");
    let base = constant(&limit, "BASE_LOCK_SECS");
    let max = constant(&limit, "MAX_LOCK_SECS");
    assert_eq!(
        max % 60,
        0,
        "the cap is no longer whole minutes: say it in seconds in SECURITY.md"
    );
    format!(
        "{} are free, then {base} seconds, doubling, up to {} minutes",
        word(free),
        max / 60
    )
}

#[test]
fn the_passphrase_limit_in_security_md_is_the_limit_in_the_code() {
    let security = squash(&read("SECURITY.md"));
    let want = schedule();
    assert!(
        security.contains(&want),
        "SECURITY.md no longer says `{want}` (proto/klatch/src/proof/limit.rs)"
    );
}

#[test]
fn recover_and_restore_are_documented_with_the_limit_the_code_applies_to_them() {
    let security = squash(&read("SECURITY.md"));
    assert!(
        !security.contains("have no failure limit"),
        "SECURITY.md says recover and restore have no failure limit; proof/filelimit.rs applies one (#1281)"
    );
    // the code: both acts charge the file limit before the code is checked, on the passphrase schedule
    let proof = read("proto/klatch/src/proof/recovery.rs");
    let recover = proof
        .split("pub fn recovery_proof_for_recover(")
        .nth(1)
        .expect("recovery_proof_for_recover");
    assert!(
        recover
            .split("\n}\n")
            .next()
            .unwrap()
            .contains("charge_file_limit(db)"),
        "recover no longer charges the file limit"
    );
    let restore = proof
        .split("pub fn recovery_proof_for_restore(")
        .nth(1)
        .expect("recovery_proof_for_restore");
    assert!(
        restore
            .split("\n}\n")
            .next()
            .unwrap()
            .contains("charge_file_limit(db)"),
        "restore no longer charges the file limit"
    );
    let file = read("proto/klatch/src/proof/filelimit.rs");
    assert!(
        file.contains("limit::remaining(") && file.contains(".recovery-fails"),
        "the file limit is no longer on the passphrase schedule in a `.recovery-fails` file"
    );
    // the text: the same schedule, in the file beside the store
    let want = format!(
        "These attempts have the same failure limit as the passphrase, kept in a file beside the store (`<store>.recovery-fails`, #1281): {}",
        schedule()
    );
    assert!(
        security.contains(&want),
        "SECURITY.md no longer says `{want}`"
    );
}

#[test]
fn ask_ref_snippets_are_stored_in_the_clear_and_security_md_says_so() {
    let security = squash(&read("SECURITY.md"));
    // the code: the snippet and the value go into the store as given, with no sealing step
    let asks = read("proto/klatch/src/store/sqlite/api/asks.rs");
    assert!(
        asks.contains(
            "INSERT INTO ask_refs(room,seq,pos,kind,value,label,snippet) VALUES(?1,?2,?3,?4,?5,?6,?7)"
        ),
        "the ask_refs insert changed: if the snippet is now sealed, correct SECURITY.md and this test"
    );
    let want = "An ask's references (`--ref`) are stored in the clear too: the snippet and the value of a reference are plain text inside the encrypted store, even in a sealed room";
    assert!(
        security.contains(want),
        "SECURITY.md no longer says `{want}`"
    );
}

#[test]
fn text_given_as_an_argument_is_documented_as_visible_to_ps_and_shell_history() {
    let security = squash(&read("SECURITY.md"));
    let want = "Message text and other text given as a command argument is readable by every local user with `ps` while the command runs and stays in shell history";
    assert!(
        security.contains(want),
        "SECURITY.md no longer says `{want}`"
    );
}

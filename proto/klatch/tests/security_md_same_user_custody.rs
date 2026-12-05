//! What SECURITY.md and the review pack say about the admin key and the same-user limits cannot lose a measured fact
//! (#371, #1261, #1581, #2198; owner decision 2026-12-05). The document test quotes the facts and fails if one is
//! removed or softened. A document test only: it checks the text, not that the measurements are right.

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

fn require(file: &str, phrases: &[&str]) {
    let text = squash(&read(file));
    for p in phrases {
        assert!(text.contains(p), "{file} no longer says `{p}`");
    }
}

#[test]
fn security_md_states_the_legacy_keychain_prompt_as_measured() {
    require(
        "SECURITY.md",
        &[
            "measured 2026-12-05 on macOS 27.2.1 arm64",
            "an item created with an empty trusted-app list triggers a Keychain dialog for a read from a different binary of the same user",
            "the read succeeded only after the user clicked Allow",
            "this gates a human click",
            "an agent that can drive the screen or knows the keychain password can pass it",
            "whether an agent can click the dialog was not tested",
            "the Deny path's error code was not exercised",
        ],
    );
}

#[test]
fn security_md_states_why_user_presence_is_not_built() {
    require(
        "SECURITY.md",
        &[
            "SecAccessControl user-presence",
            "keychain-access-groups entitlement and a provisioning profile",
            "-34018 for ad-hoc and Apple Development signed command-line binaries",
            "an entitled binary without a profile is killed at launch",
            "tied to Developer ID (#424) and not built",
        ],
    );
}

#[test]
fn security_md_states_the_store_rewrite_limit_and_where_it_stops() {
    require(
        "SECURITY.md",
        &[
            "a same-user process that holds the store key can rewrite the admin passphrase verifier and rows",
            "a change made by SQL on the open store is not audited",
            "Linux has no mechanism that holds against a same-user process without a daemon",
            "design/items/2199-linux-key-custody-no-daemon.md",
            "only a separate-user helper held",
            "a hostile process under the same account is out of scope for the first release",
            "a signed helper or external review revisits it",
        ],
    );
}

#[test]
fn the_review_pack_lists_the_same_limits() {
    require(
        "research/security-review-pack.md",
        &[
            "owner decision 2026-12-05",
            "a per-read human prompt",
            "gates a human click",
            "-34018",
            "a change made by SQL on the open store is not audited",
            "only a separate-user helper held",
            "a signed helper or external review revisits it",
        ],
    );
}

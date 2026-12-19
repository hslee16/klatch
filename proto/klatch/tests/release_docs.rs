//! The release documents cannot drift from the code (#433): VERSIONING.md states the protocol and store schema
//! versions this build has, and CHANGELOG.md has an entry for this version. Both are drift guards of a value in the code.
//! The checks that RELEASING.md merely mentions a file or a command are gone (#3109): `release/check-versions.sh` checks
//! the places a version lives, and a sentence that is present proves nothing a reviewer reading the diff does not see.

use std::path::Path;

fn read(rel: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
    .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn the_release_documents_state_what_this_build_has() {
    let doc = read("VERSIONING.md");
    let protocol = format!(
        "Wire protocol version: {}",
        klatch::protocol::PROTOCOL_VERSION
    );
    let schema = format!("Store schema version: {}", klatch::store::SCHEMA_VERSION);
    assert!(
        doc.contains(&protocol),
        "VERSIONING.md must say '{protocol}'"
    );
    assert!(doc.contains(&schema), "VERSIONING.md must say '{schema}'");

    let log = read("CHANGELOG.md");
    assert!(
        log.contains("## [Unreleased]"),
        "Keep a Changelog keeps an Unreleased section"
    );
    let heading = format!("## [{}]", env!("CARGO_PKG_VERSION"));
    assert!(
        log.contains(&heading),
        "CHANGELOG.md has no '{heading}' entry"
    );
}

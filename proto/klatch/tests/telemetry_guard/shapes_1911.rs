//! The tests of #1911 (review of #1905): a name that one table renames to `ureq` counts as `ureq` even when a later table,
//! a target table or the workspace gives the same name another crate. Cargo resolves each table on its own.

use super::{holes, jev_http_problems_of};

/// A manifest whose default build turns on `dep:web`, with `dependencies` after its features.
fn manifest(dependencies: &str) -> String {
    let features =
        holes::UREQ_FEATURES.replace("default = [\"cli\"]", "default = [\"cli\", \"dep:web\"]");
    format!("{features}{}\n{dependencies}\n", holes::UREQ_DEPENDENCY)
}

fn refused(toml: &str, workspace: &str) -> bool {
    jev_http_problems_of(toml, workspace)
        .iter()
        .any(|p| p.contains("turns on the Jev HTTP client"))
}

const UREQ_WEB: &str = "[dependencies]\nweb = { package = \"ureq\", optional = true }\n";

/// The rename to `ureq` stands whatever another table says about the same name.
#[test]
fn a_later_table_naming_web_another_crate_does_not_hide_the_ureq_rename() {
    for (what, later) in [
        (
            "a dev table",
            "[dev-dependencies.web]\npackage = \"serde\"\n",
        ),
        (
            "a dev table, inline",
            "[dev-dependencies]\nweb = { package = \"serde\" }\n",
        ),
        (
            "a target table",
            "[target.'cfg(windows)'.dependencies.web]\npackage = \"serde\"\n",
        ),
        (
            "a build table",
            "[build-dependencies]\nweb = { package = \"serde\" }\n",
        ),
        (
            "a dotted key",
            "[dev-dependencies]\nweb.package = \"serde\"\n",
        ),
    ] {
        let toml = manifest(&format!("{UREQ_WEB}{later}"));
        assert!(refused(&toml, ""), "accepted: {what}");
    }
}

/// The same when the other crate comes first.
#[test]
fn an_earlier_table_naming_web_another_crate_does_not_hide_the_ureq_rename() {
    let toml = manifest(&format!(
        "[dev-dependencies.web]\npackage = \"serde\"\n{UREQ_WEB}"
    ));
    assert!(refused(&toml, ""));
}

/// A workspace entry for the same name does not replace the member's own rename.
#[test]
fn a_workspace_entry_naming_web_another_crate_does_not_hide_the_members_rename() {
    let toml = manifest(UREQ_WEB);
    let workspace = "[workspace.dependencies]\nweb = { package = \"serde\" }\n";
    assert!(refused(&toml, workspace));
}

/// Neighbours: a name that is never `ureq` stays accepted.
#[test]
fn a_name_that_no_table_renames_to_ureq_stays_accepted() {
    let toml = manifest(
        "[dependencies]\nweb = { package = \"serde\", optional = true }\n[dev-dependencies]\nweb = { package = \"serde_json\" }\n",
    );
    assert!(!refused(&toml, ""));
}

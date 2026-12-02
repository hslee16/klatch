//! Which files are commands of the CLI (#1928), and the tests: the comparison reads backslashes and slashes alike, so a Windows manifest
//! directory (`C:\\repo\\proto\\klatch`) and scanned paths that mix separators still match, and nothing else does.

/// Whether the file is a command of the CLI: under `src/commands` of this crate, by its full path. A checkout in a
/// directory named `commands` or `src`, a `commands` directory elsewhere in the crate, and another crate's
/// `src/commands` are no command.
pub(super) fn is_cli_file(file: &str) -> bool {
    is_cli_file_in(env!("CARGO_MANIFEST_DIR"), file)
}

/// `is_cli_file` for the crate in `root`. A backslash and a slash are the same separator on both sides (a Windows manifest
/// directory and paths that mix them, #1928).
pub(super) fn is_cli_file_in(root: &str, file: &str) -> bool {
    let unix = |s: &str| s.replace('\\', "/");
    unix(file).starts_with(&format!(
        "{}/src/commands/",
        unix(root).trim_end_matches('/')
    ))
}

#[test]
fn a_command_file_matches_whatever_separators_the_root_and_the_path_use() {
    for (root, file) in [
        ("/repo/proto/klatch", "/repo/proto/klatch/src/commands/a.rs"),
        (
            "C:\\repo\\proto\\klatch",
            "C:\\repo\\proto\\klatch\\src\\commands\\a.rs",
        ),
        (
            "C:\\repo\\proto\\klatch",
            "C:/repo/proto/klatch/src/commands/a.rs",
        ),
        (
            "C:/repo/proto/klatch",
            "C:\\repo\\proto\\klatch\\src\\commands\\sub\\a.rs",
        ),
    ] {
        assert!(is_cli_file_in(root, file), "{root} {file}");
    }
}

#[test]
fn nothing_else_is_a_command_file() {
    let root = "C:\\repo\\proto\\klatch";
    for file in [
        "C:/repo/proto/klatch/src/commands2/a.rs",
        "C:/repo/proto/klatch/src/commands.rs",
        "C:/repo/proto/klatch/src/gateway/commands/a.rs",
        "C:/repo/proto/klatch-server/src/commands/a.rs",
        "C:/other/proto/klatch/src/commands/a.rs",
        "C:/repo/proto/klatch/tests/src/commands/a.rs",
        "src/commands/a.rs",
    ] {
        assert!(!is_cli_file_in(root, file), "{file}");
    }
}

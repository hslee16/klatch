//! Which files are commands of the CLI (#1928), and the tests: the comparison reads backslashes and slashes alike, so a Windows manifest
//! directory (`C:\\repo\\proto\\klatch`) and scanned paths that mix separators still match, and nothing else does.

/// The command modules of the CLI under `src`: a directory (ending in `/`) or one file. They print their operator's own
/// data, and what other members posted to the operator's terminal, on purpose, so the print macros are not sinks there
/// (#1900, #1865); the error and log macros still are.
const CLI_ENTRIES: &[&str] = &[
    "commands/",
    "admin/",
    "main.rs",
    "run.rs",
    "worker.rs",
    "anchor.rs",
    "roles.rs",
    "judge.rs",
];

/// Whether the file is a command of the CLI: a `CLI_ENTRIES` entry of this crate's `src`, by its full path. A checkout in
/// a directory named like one, an entry elsewhere in the crate, and another crate's are no command.
pub(super) fn is_cli_file(file: &str) -> bool {
    is_cli_file_in(env!("CARGO_MANIFEST_DIR"), file)
}

/// `is_cli_file` for the crate in `root`. A backslash and a slash are the same separator on both sides (a Windows manifest
/// directory and paths that mix them, #1928).
pub(super) fn is_cli_file_in(root: &str, file: &str) -> bool {
    let unix = |s: &str| s.replace('\\', "/");
    let file = unix(file);
    let src = format!("{}/src/", unix(root).trim_end_matches('/'));
    file.strip_prefix(&src).is_some_and(|under| {
        CLI_ENTRIES
            .iter()
            .any(|e| under == *e || (e.ends_with('/') && under.starts_with(e)))
    })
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

/// The command modules at the top of `src` and in `admin` print their operator's own data to the operator's terminal on
/// purpose, like `src/commands` (#1865).
#[test]
fn the_other_command_modules_are_command_files() {
    let root = "/repo/proto/klatch";
    for entry in [
        "admin/acts.rs",
        "admin/sub/x.rs",
        "main.rs",
        "run.rs",
        "worker.rs",
        "anchor.rs",
        "roles.rs",
        "judge.rs",
    ] {
        let file = format!("{root}/src/{entry}");
        assert!(is_cli_file_in(root, &file), "{entry}");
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
        "C:/repo/proto/klatch/src/admin2/a.rs",
        "C:/repo/proto/klatch/src/main.rsx",
        "C:/repo/proto/klatch/src/rolesx.rs",
        "C:/repo/proto/klatch/src/gateway/main.rs",
        "C:/repo/proto/klatch/src/domain/run.rs",
    ] {
        assert!(!is_cli_file_in(root, file), "{file}");
    }
}

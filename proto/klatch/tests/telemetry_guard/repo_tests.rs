//! The tests that hold the real repository to the manifest, dependency and document rules: the dependency tree has no
//! networking crate, the client connects are in no default feature, and no document pipes a download into a shell.
//! Moved here from `no_telemetry.rs` (#1441, a behaviour-preserving split by responsibility).

use std::process::Command;

use super::{
    client_feature_problems, feature_bodies, manifest, network_crates_in, repo, tree_crates,
};

#[test]
fn no_networking_crate_is_in_the_dependency_tree() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "tree",
            "-p",
            "klatch",
            "--edges",
            "normal",
            "--prefix",
            "none",
            "--offline",
        ])
        .current_dir(manifest(""))
        .output()
        .expect("run cargo tree");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree = String::from_utf8(out.stdout).unwrap();
    let deps = tree_crates(&tree);
    let found = network_crates_in(&deps);
    assert!(
        found.is_empty(),
        "a networking crate is in klatch's dependencies: {found:?}"
    );
    assert!(deps.len() > 20, "the tree looks empty: {deps:?}");
}

/// The Rust client's socket connect (#1095) is a feature of its own: no default feature turns it on, so the shipped
/// `klatch` binary contains no socket code, and it brings in nothing but the client.
#[test]
fn the_client_socket_is_in_no_default_feature() {
    let problems = client_feature_problems(
        &feature_bodies(),
        "client-socket",
        &["default", "client", "cli"],
    );
    assert!(problems.is_empty(), "{problems:?}");
}

/// The Rust client's HTTP connect (#1122) is a feature of its own, like the socket connect: no default feature turns it
/// on, so the shipped `klatch` binary (and so every wheel, the npm package and the Homebrew build, which build with the
/// default features) contains no network socket type, and it brings in nothing but the client.
#[test]
fn the_client_http_is_in_no_default_feature() {
    let problems = client_feature_problems(&feature_bodies(), "client-http", &[]);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn the_documents_never_tell_anyone_to_pipe_a_download_into_a_shell() {
    let read = |doc: &str| std::fs::read_to_string(repo(doc)).unwrap();
    let found = super::pipes::documents_piping_a_download(&read);
    assert!(found.is_empty(), "pipes a download into a shell: {found:?}");
}

//! The minimum supported Rust version (#2149). The crates use edition 2024 and dependencies that need a recent compiler,
//! so a user on a distribution's old cargo must be told the requirement up front ("requires rustc X or newer") instead
//! of getting a manifest parse error. Every workspace member declares the one workspace value, and the README names it
//! next to the `cargo install` line.

use std::path::Path;

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The value of `key = "value"` on the first line of the manifest that starts with it.
fn quoted(manifest: &str, key: &str) -> Option<String> {
    manifest
        .lines()
        .find(|l| l.trim_start().starts_with(&format!("{key} =")))
        .and_then(|l| {
            l.split_once('=')
                .map(|(_, v)| v.trim().trim_matches('"').to_string())
        })
}

#[test]
fn the_workspace_declares_one_rust_version() {
    let ws = read("../Cargo.toml");
    let v = quoted(&ws, "rust-version").expect("[workspace.package] rust-version");
    assert!(
        v.split('.').count() == 2 && v.split('.').all(|p| p.parse::<u32>().is_ok()),
        "rust-version should be major.minor, got {v}"
    );
    let minor: u32 = v.split('.').nth(1).unwrap().parse().unwrap();
    assert!(minor >= 85, "edition 2024 needs Rust 1.85, got {v}");
}

#[test]
fn every_member_inherits_the_workspace_rust_version() {
    let ws = read("../Cargo.toml");
    let members = ws
        .split("members = [")
        .nth(1)
        .and_then(|s| s.split(']').next())
        .expect("workspace members");
    let mut seen = 0;
    for m in members
        .split(',')
        .map(|m| m.trim().trim_matches('"'))
        .filter(|m| !m.is_empty())
    {
        let manifest = read(&format!("../{m}/Cargo.toml"));
        assert!(
            manifest
                .lines()
                .any(|l| l.trim() == "rust-version.workspace = true"),
            "{m}/Cargo.toml must say `rust-version.workspace = true` so all crates share one minimum"
        );
        seen += 1;
    }
    assert!(seen >= 3, "found only {seen} members");
}

#[test]
fn the_readme_states_the_minimum_next_to_cargo_install() {
    let v = quoted(&read("../Cargo.toml"), "rust-version").unwrap();
    let readme = read("../../README.md");
    let at = readme
        .find("cargo install klatch")
        .expect("cargo install line");
    let near = &readme[at..(at + 700).min(readme.len())];
    assert!(
        near.contains(&format!("Rust {v}")),
        "README must say `Rust {v}` right after the cargo install line"
    );
    assert!(
        near.contains("rustup"),
        "README should name rustup as the way to get it"
    );
}

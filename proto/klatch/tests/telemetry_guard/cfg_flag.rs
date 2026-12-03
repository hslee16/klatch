//! Build configuration that turns `cfg(test)` on for a non-test build (#1790 item 2). The source scan refuses a build
//! script that prints `cargo:rustc-cfg=test` and a string `--cfg test`; the same switch can sit in a file that is not Rust:
//! `rustflags` in a `.cargo/config.toml`, `RUSTFLAGS` in a workflow or a script. With it on, every "declared under
//! cfg(test)" allowance of the network guards would cover shipped code.

use std::path::{Path, PathBuf};

use super::repo;

/// Whether `text` passes `--cfg test` (or `--cfg=test`, quoted, in a TOML array, or split over lines) to rustc. Other cfgs
/// (`--cfg shuttle`, `--cfg kani`) are fine, and `--cfg feature="test"` is a feature, not `test`.
pub fn turns_cfg_test_on(text: &str) -> bool {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || "\"',[]\\=".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).any(|w| w[0] == "--cfg" && w[1] == "test")
}

/// The files that can carry compiler flags: the cargo config files at the places cargo reads them from the repository,
/// the workflows, and the scripts and installers that run builds.
fn flag_files() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = [
        ".cargo/config.toml",
        ".cargo/config",
        "proto/.cargo/config.toml",
        "proto/.cargo/config",
        "proto/klatch/.cargo/config.toml",
        "proto/klatch-server/.cargo/config.toml",
    ]
    .iter()
    .map(|rel| repo(rel))
    .collect();
    for dir in [".github/workflows", "proto/scripts", "release", "install"] {
        collect(&repo(dir), &mut out);
    }
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for e in read.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// The files of the repository that turn `cfg(test)` on for a build.
pub fn cfg_test_flag_files() -> Vec<String> {
    flag_files()
        .into_iter()
        .filter(|p| std::fs::read_to_string(p).is_ok_and(|t| turns_cfg_test_on(&t)))
        .map(|p| p.display().to_string())
        .collect()
}

//! The `Cargo.toml` keys that name a Rust source file (#1790 item 6): `build`, and `path` of `[lib]`, `[[bin]]`,
//! `[[test]]`, `[[example]]` and `[[bench]]`. `crate_sources` reads `src`, `tests`, `fuzz`, `examples`, `benches` and
//! `build.rs`; a manifest that points a build script or a target at any other `.rs` file would run code the guards never
//! read. Fail closed: a path outside the scanned set is a finding naming the key and the path.
#![allow(dead_code)]

use std::path::{Component, Path, PathBuf};

use super::items::crate_sources;

/// `p` with `.` and `..` resolved by text, no file system access; `None` when it climbs above its start or is absolute.
fn lexical(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

/// The table a section header opens (`[[bin]]` is `bin`, `[package.metadata.x]` is `package.metadata.x`).
fn section_name(line: &str) -> Option<String> {
    let inner = line.strip_prefix('[')?;
    let inner = inner.strip_prefix('[').unwrap_or(inner);
    let end = inner.find(']')?;
    Some(inner[..end].trim().to_string())
}

/// `key = value` with the trailing comment removed (a `#` inside quotes stays).
fn key_value(line: &str) -> Option<(&str, String)> {
    let (k, v) = line.split_once('=')?;
    let mut quote = None;
    let mut cut = v.len();
    for (i, c) in v.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '#') => {
                cut = i;
                break;
            }
            _ => {}
        }
    }
    Some((k.trim(), v[..cut].trim().to_string()))
}

/// Whether `key` in `section` names a Rust source file the build compiles.
fn names_source(section: &str, key: &str) -> bool {
    match section {
        "package" => key == "build",
        "lib" | "bin" | "test" | "example" | "bench" => key == "path",
        _ => false,
    }
}

/// The problems of the manifest at `root/Cargo.toml`, one line each: a build script or target path that is not a file of
/// `crate_sources`, a value that is not a plain string (or `false` for `build`), a missing manifest.
pub fn manifest_problems(root: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(root.join("Cargo.toml")) else {
        return vec![format!(
            "{}: no Cargo.toml, so what the crate builds is unknown",
            root.display()
        )];
    };
    let scanned: Vec<PathBuf> = crate_sources(root)
        .iter()
        .filter_map(|p| p.strip_prefix(root).ok().map(Path::to_path_buf))
        .collect();
    let mut section = String::new();
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            section = section_name(line).unwrap_or_default();
            continue;
        }
        let Some((key, value)) = key_value(line) else {
            continue;
        };
        if !names_source(&section, key) {
            continue;
        }
        let at = format!("Cargo.toml [{section}] {key}");
        if section == "package" && value == "false" {
            continue;
        }
        let plain = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')));
        let Some(path) = plain.filter(|p| !p.contains('\\')) else {
            out.push(format!("{at} = {value} is not a plain path string"));
            continue;
        };
        match lexical(Path::new(path)) {
            Some(rel) if scanned.contains(&rel) => {}
            _ => out.push(format!(
                "{at} = \"{path}\" is not a source file the guard reads (src, tests, fuzz, examples, benches, build.rs)"
            )),
        }
    }
    out
}

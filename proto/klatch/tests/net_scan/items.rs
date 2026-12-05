//! Items read from tokens: `mod name;` declarations and their attributes, the files a `#[path]` or `include!` names, the
//! places a program is started through `Command` (whether under `#[cfg(test)]` is read by `gated`), and the crate's
//! sources to scan.

use std::path::{Path, PathBuf};

use super::gated::in_test_item;
use super::lex::{
    Tok, close_checked, close_of, id, is_p, kind_text, next_p, str_at, tokenize, tokens_are,
    type_item_at,
};
use super::paths::{assoc_method_at, paths};

/// The string at `k` when it is the only argument, closed by the `)` after it.
fn literal_arg(t: &[Tok], k: usize) -> Option<String> {
    str_at(t, k)
        .filter(|_| is_p(t, k + 1, ')'))
        .map(str::to_string)
}

/// The file a `#[path = "..."]` at `k` (the `path`) names.
fn attr_path_at(t: &[Tok], k: usize) -> Option<String> {
    let is_attr =
        id(t, k) == Some("path") && is_p(t, k + 1, '=') && is_p(t, k.wrapping_sub(1), '[');
    is_attr
        .then(|| str_at(t, k + 2).map(str::to_string))
        .flatten()
}

/// What an `include!(..)` at `k` (the `include`) names: the file when its argument is a string literal, and
/// `include!(non-literal)` otherwise (`include!(concat!(env!("CARGO_MANIFEST_DIR"), ..))` builds a path the scan cannot
/// read; it reads as a target that is not a Rust file, which the callers refuse).
fn include_at(t: &[Tok], k: usize) -> Option<String> {
    let is_include = id(t, k) == Some("include") && is_p(t, k + 1, '!') && is_p(t, k + 2, '(');
    if !is_include {
        return None;
    }
    Some(str_at(t, k + 3).map_or_else(|| "include!(non-literal)".to_string(), str::to_string))
}

/// The file a `path = "..."` inside the `cfg_attr(..)` whose `cfg_attr` is at `k` names, with its line (a `#[path]` the
/// attribute adds when its condition holds).
fn cfg_attr_paths_at(t: &[Tok], k: usize) -> Vec<(usize, String)> {
    if id(t, k) != Some("cfg_attr") || !is_p(t, k + 1, '(') {
        return Vec::new();
    }
    let close = close_of(t, k + 1);
    (k + 2..close)
        .filter(|&j| id(t, j) == Some("path") && is_p(t, j + 1, '=') && !is_p(t, j - 1, '.'))
        .filter_map(|j| str_at(t, j + 2).map(|s| (t[j].line, s.to_string())))
        .collect()
}

/// The files a `#[path = "..."]` attribute (also one `cfg_attr` adds) or an `include!("...")` names, as written, with the
/// line.
///
/// A `#[path]` (also one `cfg_attr` adds) inside an inline `mod name { .. }` is reported as `INLINE_MOD_PATH` instead of its
/// target: rustc resolves it against the directory of that mod, which this scan does not track, so it fails closed (#1787).
pub fn path_targets(src: &str) -> Vec<(usize, String)> {
    let t = tokenize(src);
    let mut out = Vec::new();
    let inline = inside_inline_mod(&t);
    for k in 0..t.len() {
        for s in [attr_path_at(&t, k), include_at(&t, k)]
            .into_iter()
            .flatten()
        {
            // an include! is read against the file, not the mod, so only a #[path] changes
            let s = if id(&t, k) == Some("path") && inline[k] {
                INLINE_MOD_PATH.to_string()
            } else {
                s
            };
            out.push((t[k].line, s));
        }
        for (line, s) in cfg_attr_paths_at(&t, k) {
            out.push((
                line,
                if inline[k] {
                    INLINE_MOD_PATH.to_string()
                } else {
                    s
                },
            ));
        }
    }
    out
}

/// What `path_targets` reports for a `#[path]` inside an inline mod. It is not a Rust file name, so the callers refuse it.
pub const INLINE_MOD_PATH: &str = "a #[path] inside an inline mod";

/// For each token, whether it stands between the braces of an inline `mod name { .. }`.
fn inside_inline_mod(t: &[Tok]) -> Vec<bool> {
    let mut braces: Vec<bool> = Vec::new();
    let mut open_mods = 0usize;
    let mut out = Vec::with_capacity(t.len());
    for k in 0..t.len() {
        out.push(open_mods > 0);
        if is_p(t, k, '{') {
            let is_mod =
                id(t, k.wrapping_sub(1)).is_some() && id(t, k.wrapping_sub(2)) == Some("mod");
            braces.push(is_mod);
            open_mods += usize::from(is_mod);
        } else if is_p(t, k, '}') && braces.pop() == Some(true) {
            open_mods -= 1;
        }
    }
    out
}

/// A relative file name resolved against the directory of the file that names it, with `.` and `..` folded.
pub fn resolve_relative(from_rel: &str, target: &str) -> String {
    let mut parts: Vec<&str> = from_rel.split('/').collect();
    parts.pop();
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            // a `..` out of the crate stays a `..` (the shared test helper of a sibling crate is reached that way)
            ".." => {
                if parts.last().is_some_and(|l| *l != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// The files a `#[path]` or `include!` of the file `rel` names that are not in `known`, read with `read` (a file that cannot be
/// read is left to the path check, which reports it).
fn included_by(
    rel: &str,
    text: &str,
    known: &[(String, String)],
    read: &dyn Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for (_, target) in path_targets(text) {
        let resolved = resolve_relative(rel, &target);
        let seen = known.iter().chain(&found).any(|(r, _)| *r == resolved);
        if let Some(text) = read(&resolved).filter(|_| !seen) {
            found.push((resolved, text));
        }
    }
    found
}

/// `sources` (crate-relative path, text) and every file a `#[path]` or `include!` of them names, however deep, read with `read`:
/// a file outside `src`, `tests` and `fuzz` that a source pulls in is judged like the source (#1869, #1882). Shared by the
/// guards of the `klatch` and `klatch-server` crates.
pub fn with_included(
    sources: Vec<(String, String)>,
    read: &dyn Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut all = sources;
    let mut next = 0;
    while next < all.len() {
        let (rel, text) = &all[next];
        let found = included_by(rel, text, &all, read);
        all.extend(found);
        next += 1;
    }
    all
}

/// The text of each `Command::new(...)` (also `process::Command::new(` and `std::process::Command::new(`) in the source,
/// with its line: `Command::new("git")` for a literal program and `Command::new(program)` for anything else.
pub fn command_new_calls(src: &str) -> Vec<(usize, String)> {
    let t = tokenize(src);
    let mut out = Vec::new();
    for k in 0..t.len() {
        if tokens_are(&t, k, &["Command", ":", ":", "new", "("]) {
            let arg = literal_arg(&t, k + 5)
                .map_or_else(|| "argument".to_string(), |s| format!("\"{s}\""));
            out.push((t[k].line, format!("Command::new({arg})")));
        }
    }
    out
}

/// A `mod name;` declaration with the attributes that stand directly before it, each as its tokens written without
/// spaces (`cfg(test)`, `path="daemon_tests.rs"`).
#[derive(Debug, Clone, PartialEq)]
pub struct ModDecl {
    pub name: String,
    pub line: usize,
    pub attrs: Vec<String>,
}

/// The tokens written without spaces.
fn tokens_text(t: &[Tok]) -> String {
    t.iter().map(|x| kind_text(&x.kind)).collect()
}

/// The `mod name;` declarations of the source (not `mod name { .. }`), read from tokens, so a comment, a string or the
/// spacing of the attributes cannot fake one.
pub fn mod_decls(src: &str) -> Vec<ModDecl> {
    let t = tokenize(src);
    let mut out = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut k = 0;
    while k < t.len() {
        if is_p(&t, k, '#') && is_p(&t, k + 1, '[') {
            // an attribute that is never closed ends the reading (it is a finding of `findings`)
            let Some(close) = close_checked(&t, k + 1) else {
                break;
            };
            pending.push(tokens_text(&t[k + 2..close]));
            k = close + 1;
        } else if let Some(name) = mod_decl_at(&t, k) {
            let (line, attrs) = (t[k].line, std::mem::take(&mut pending));
            out.push(ModDecl { name, line, attrs });
            k += 3;
        } else {
            if !may_stand_before_mod(&t, k) {
                pending.clear();
            }
            k += 1;
        }
    }
    out
}

/// The name of a `mod name;` at `k` (the `mod`).
fn mod_decl_at(t: &[Tok], k: usize) -> Option<String> {
    let name = id(t, k + 1).filter(|_| id(t, k) == Some("mod") && is_p(t, k + 2, ';'))?;
    Some(name.to_string())
}

/// Whether token `k` may stand between the attributes and `mod`: visibility (`pub(crate)`, `pub(in path)`) and `unsafe`.
fn may_stand_before_mod(t: &[Tok], k: usize) -> bool {
    matches!(
        id(t, k),
        Some("pub" | "unsafe" | "crate" | "super" | "self" | "in")
    ) || is_p(t, k, '(')
        || is_p(t, k, ')')
}

/// Whether the source declares `mod name;` exactly once, directly under `#[cfg(test)]` (other attributes may sit
/// between them), by tokens. A second declaration of the same module, or one without the attribute, is not accepted.
pub fn declared_under_cfg_test(src: &str, name: &str) -> bool {
    declared_with_attr(src, name, "cfg(test)")
}

/// Whether the source declares `mod name;` exactly once and with the attribute `attr` (written without spaces, like
/// `cfg(all(unix,feature="client-socket"))`) among those directly before it.
pub fn declared_with_attr(src: &str, name: &str, attr: &str) -> bool {
    let want = tokens_text(&tokenize(attr));
    let decls: Vec<ModDecl> = mod_decls(src)
        .into_iter()
        .filter(|d| d.name == name)
        .collect();
    decls.len() == 1 && decls[0].attrs.contains(&want)
}

/// The `#[path = "file"] mod name;` declarations of the source: the target as written and the attributes before it.
pub fn path_decls(src: &str) -> Vec<(String, Vec<String>)> {
    mod_decls(src)
        .into_iter()
        .filter_map(|d| {
            let target = d.attrs.iter().find_map(|a| {
                a.strip_prefix("path=\"")
                    .and_then(|r| r.strip_suffix('"'))
                    .map(str::to_string)
            })?;
            Some((target, d.attrs))
        })
        .collect()
}

/// How a program is started in the source.
#[derive(Debug, Clone, PartialEq)]
pub enum CommandUse {
    /// `Command::new(...)`, also `process::Command::new(` and `<Command>::new(`: the literal program, if it is one.
    Call {
        line: usize,
        program: Option<String>,
        in_test: bool,
    },
    /// Anything else that makes or passes a program starter: `Command::new` not called at once (`.map(Command::new)`,
    /// `let mk = Command::new;`), and a `type` item that names `Command`.
    Indirect { line: usize, what: String },
}

/// The use of `Command` at `k`: `Command::new(..)` (also `<Command>::new(..)`) called at once, or `Command::new` passed.
fn command_use_at(t: &[Tok], k: usize) -> Option<CommandUse> {
    if id(t, k) != Some("Command") {
        return None;
    }
    let new = assoc_method_at(t, k, "new")?;
    let line = t[k].line;
    Some(if is_p(t, new + 1, '(') {
        CommandUse::Call {
            line,
            program: literal_arg(t, new + 2),
            in_test: in_test_item(t, k),
        }
    } else {
        CommandUse::Indirect {
            line,
            what: "Command::new not called at once".to_string(),
        }
    })
}

/// A `type X = ... Command ...;` item at `k`.
fn command_type_at(t: &[Tok], k: usize) -> Option<CommandUse> {
    if !type_item_at(t, k) {
        return None;
    }
    let end = next_p(t, k, ';')?;
    (k..end)
        .any(|j| id(t, j) == Some("Command"))
        .then(|| CommandUse::Indirect {
            line: t[k].line,
            what: "a type that names Command".to_string(),
        })
}

/// An `impl .. for .. Command ..` at `k` (the `impl`): a trait implemented for `Command` can make a starter
/// (`Command::mk("curl")`) that no `Command::new(` names.
fn command_impl_at(t: &[Tok], k: usize) -> Option<CommandUse> {
    if id(t, k) != Some("impl") {
        return None;
    }
    let end = (k..t.len()).find(|&j| is_p(t, j, '{') || is_p(t, j, ';'))?;
    let for_at = (k..end).find(|&j| id(t, j) == Some("for"))?;
    let tr = (k + 1..for_at).rev().find_map(|j| id(t, j)).unwrap_or("?");
    (for_at..end)
        .any(|j| id(t, j) == Some("Command"))
        .then(|| CommandUse::Indirect {
            line: t[k].line,
            what: format!("a trait {tr} implemented for Command"),
        })
}

/// Every `use Command as Name;` (an import of the name already in scope: `std::process::Command as Name` is reported by
/// `findings`, and `clap::Command as Name` is another type): the type under another name hides it from every check of
/// `Command::new`.
fn command_aliases(t: &[Tok]) -> Vec<CommandUse> {
    paths(t)
        .into_iter()
        .filter(|p| p.import && p.alias.is_some() && p.segs == ["Command"])
        .map(|p| CommandUse::Indirect {
            line: p.line,
            what: "Command under another name".to_string(),
        })
        .collect()
}

/// Every place the source starts, or could start, a program through `Command` (by identifier, not by text).
pub fn command_uses(src: &str) -> Vec<CommandUse> {
    let t = tokenize(src);
    let mut out: Vec<CommandUse> = (0..t.len()).filter_map(|k| command_use_at(&t, k)).collect();
    // a `type X = ... Command ...;`, an `impl .. for Command`, a `use .. Command as X;`
    out.extend((0..t.len()).filter_map(|k| command_type_at(&t, k)));
    out.extend((0..t.len()).filter_map(|k| command_impl_at(&t, k)));
    out.extend(command_aliases(&t));
    out
}

/// Every `.rs` file under `dir`, recursively, except the directories `skip` names.
fn walk(dir: &Path, skip: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for p in read.flatten().map(|e| e.path()) {
        if p.is_dir() {
            if !skip(&p) {
                walk(&p, skip, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Whether `p` is where cargo puts build output for the crate at `root`: `<root>/target` or
/// `<root>/fuzz/{target,corpus,artifacts}`.
fn is_build_output(root: &Path, p: &Path) -> bool {
    p == root.join("target")
        || ["target", "corpus", "artifacts"]
            .iter()
            .any(|n| p == root.join("fuzz").join(n))
}

/// The crate's own Rust sources to scan, by the rule of the guards: everything under `src`, `tests`, `fuzz`, `examples` and `benches`, and
/// `build.rs`. Only the build output is skipped, and only where cargo puts it: `<root>/target`, and the cargo-fuzz
/// directories `<root>/fuzz/{target,corpus,artifacts}`. A directory of that name anywhere else (under `src`, say) is
/// ordinary source and is read.
pub fn crate_sources(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let skip = |p: &Path| is_build_output(root, p);
    let mut files = Vec::new();
    for d in ["src", "tests", "fuzz", "examples", "benches"] {
        walk(&root.join(d), &skip, &mut files);
    }
    if root.join("build.rs").is_file() {
        files.push(root.join("build.rs"));
    }
    files.sort();
    files
}

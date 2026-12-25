//! The `[features]` rules: which features a default build may reach, read from the manifest text. A feature is judged by
//! everything it turns on, through any number of other features (#1848), not only by its own body.

use std::collections::{BTreeMap, BTreeSet};

use super::{deps, manifest};

/// The features every default build is made of: the `klatch` binary, the wheels, the npm package and Homebrew build with
/// `default`, and a Rust integrator asks for `client`.
pub const SHIPPED: &[&str] = &["default", "client", "cli"];

/// Whether a line of a manifest is neither a comment nor blank.
fn is_content(t: &str) -> bool {
    !t.starts_with('#') && !t.is_empty()
}

/// The lines of the `[features]` section of a Cargo.toml, without comments and blank lines. The header must be written
/// exactly: any other spelling hides the section, and the checks then find the shipped features missing (fail closed).
fn feature_lines(toml: &str) -> Vec<&str> {
    let mut in_features = false;
    let mut out = Vec::new();
    for t in toml.lines().map(str::trim) {
        if t.starts_with('[') {
            in_features = t == "[features]";
        } else if in_features && is_content(t) {
            out.push(t);
        }
    }
    out
}

/// The body of each feature of a Cargo.toml, by name (a feature may span several lines).
pub fn feature_bodies_of(toml: &str) -> BTreeMap<String, String> {
    let mut current = String::new();
    let mut bodies = BTreeMap::<String, String>::new();
    for t in feature_lines(toml) {
        let (name, rest) = t.split_once('=').unzip();
        if let Some(name) = name {
            current = name.trim().to_string();
        }
        bodies
            .entry(current.clone())
            .or_default()
            .push_str(rest.unwrap_or(t));
    }
    bodies
}

/// The body of each feature in this crate's Cargo.toml, by name.
pub fn feature_bodies() -> BTreeMap<String, String> {
    let toml = std::fs::read_to_string(manifest("Cargo.toml")).unwrap();
    let bodies = feature_bodies_of(&toml);
    assert!(!bodies.is_empty(), "a features section");
    bodies
}

/// The feature names of `bodies` that are not plain (letters, digits, `-`, `_`, `+`, `.`), such as a quoted key, and the
/// bodies that hold a backslash: the walk compares names exactly and does not decode TOML escapes (`\u002d` is `-` to
/// Cargo, #1868), so a name or value it could not follow is a problem, not a feature it skips.
fn unreadable(bodies: &BTreeMap<String, String>) -> Vec<String> {
    let plain = |n: &str| {
        !n.is_empty()
            && n.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_+.".contains(c))
    };
    let names = bodies
        .keys()
        .filter(|n| !plain(n))
        .map(|n| format!("a feature name the check cannot follow: {n}"));
    let escaped = bodies
        .iter()
        .filter(|(_, body)| body.contains('\\'))
        .map(|(n, body)| {
            format!("a feature with an escape the check does not decode: {n} = {body}")
        });
    names.chain(escaped).collect()
}

/// The quoted items of a feature body, in either quote TOML allows.
fn items(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(open) = rest.find(['"', '\'']) {
        let quote = &rest[open..open + 1];
        let after = &rest[open + 1..];
        let Some(close) = after.find(quote) else {
            break;
        };
        out.push(&after[..close]);
        rest = &after[close + 1..];
    }
    out
}

/// Every feature of `bodies` that `root` turns on, through any number of other features, `root` itself included.
pub fn reachable(bodies: &BTreeMap<String, String>, root: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![root.to_string()];
    while let Some(name) = todo.pop() {
        let Some(body) = bodies.get(&name) else {
            continue;
        };
        if seen.insert(name) {
            todo.extend(items(body).into_iter().map(str::to_string));
        }
    }
    seen
}

/// The features of `bodies` that turn on `feature`, by name or through other features, among `names` (or among every other
/// feature, when `names` is empty).
fn features_turning_on(
    bodies: &BTreeMap<String, String>,
    feature: &str,
    names: &[&str],
) -> Vec<String> {
    let judged = |name: &str| {
        if names.is_empty() {
            name != feature
        } else {
            names.contains(&name)
        }
    };
    bodies
        .iter()
        .filter(|(name, body)| {
            judged(name) && (body.contains(feature) || reachable(bodies, name).contains(feature))
        })
        .map(|(name, body)| format!("{name} turns on {feature}: {body}"))
        .collect()
}

/// What is wrong with how a feature of `bodies` treats the client feature `feature`: one of the features `names` (or every
/// other feature, when `names` is empty) turns it on or is missing, or it brings in more than the client.
pub fn client_feature_problems(
    bodies: &BTreeMap<String, String>,
    feature: &str,
    names: &[&str],
) -> Vec<String> {
    let mut out = features_turning_on(bodies, feature, names);
    out.extend(unreadable(bodies));
    let missing = names.iter().filter(|name| !bodies.contains_key(**name));
    out.extend(missing.map(|name| format!("no feature {name}")));
    let body = bodies.get(feature);
    if body.is_none_or(|b| b.trim() != "[\"client\"]") {
        out.push(format!(
            "{feature} brings in more than the client: {body:?}"
        ));
    }
    out
}

/// What is wrong with how the features of `bodies` treat the Jev HTTP client (#871): a feature a shipped feature reaches
/// is `jev-http` or turns on `jev-http` or `ureq`, a shipped feature is missing, a feature name is not plain, or `jev-http`
/// is not where `ureq` comes in.
pub fn jev_http_problems(bodies: &BTreeMap<String, String>) -> Vec<String> {
    jev_problems(bodies, &[])
}

/// What is wrong with how the manifest `toml`, in the workspace whose manifest is `workspace`, treats the Jev HTTP client:
/// `jev_http_problems`, with every name `ureq` is renamed to (#1868) counted as `ureq`, and any rename the check cannot
/// read.
pub fn jev_http_problems_of(toml: &str, workspace: &str) -> Vec<String> {
    let (mut renames, mut out) = deps::renames_in(toml);
    let (inherited, unread) = deps::renames_in(workspace);
    deps::merge_renames(&mut renames, inherited);
    out.extend(unread);
    let aliases: Vec<&str> = renames
        .iter()
        .filter(|(key, package)| package.as_str() == "ureq" && key.as_str() != "ureq")
        .map(|(key, _)| key.as_str())
        .collect();
    out.extend(jev_problems(&feature_bodies_of(toml), &aliases));
    out
}

/// What is wrong with the library manifest `toml`: since the Jev client moved to the bench (#3262) it has no HTTP client
/// at all, so no `jev-http` feature, no feature that names one and no `ureq` dependency under any name.
pub fn library_http_client_problems(toml: &str, workspace: &str) -> Vec<String> {
    let mut out = jev_http_problems_of(toml, workspace);
    out.retain(|p| p != NOT_WHERE_UREQ_COMES_IN);
    if feature_bodies_of(toml).contains_key("jev-http") {
        out.push("the library has a jev-http feature".to_string());
    }
    let lines = toml.lines().map(str::trim).filter(|l| is_content(l));
    for line in lines {
        let declared = line.starts_with("ureq ")
            || line.starts_with("ureq.")
            || line.starts_with("ureq=")
            || line.contains("dependencies.ureq]")
            || (line.contains("package") && line.contains("\"ureq\""));
        if declared {
            out.push(format!("the library declares an HTTP client: {line}"));
        }
    }
    out
}

const NOT_WHERE_UREQ_COMES_IN: &str = "jev-http is not where the HTTP client comes in";

/// `jev_http_problems`, with `aliases` the other names `ureq` goes by.
fn jev_problems(bodies: &BTreeMap<String, String>, aliases: &[&str]) -> Vec<String> {
    let mut out = unreadable(bodies);
    for name in SHIPPED {
        out.extend(shipped_jev_problems(bodies, name, aliases));
    }
    if !bodies
        .get("jev-http")
        .is_some_and(|b| b.contains("dep:ureq"))
    {
        out.push(NOT_WHERE_UREQ_COMES_IN.to_string());
    }
    out
}

/// Whether the feature `name`, with this body, is the Jev HTTP client or turns it on, `ureq` going by `aliases` too.
fn is_jev_http(name: &str, body: &str, aliases: &[&str]) -> bool {
    let named = ["jev-http", "ureq"]
        .iter()
        .chain(aliases)
        .any(|n| body.contains(n));
    name == "jev-http" || named
}

/// What is wrong with the shipped feature `name` and the Jev HTTP client: it is missing, or reaches the client.
fn shipped_jev_problems(
    bodies: &BTreeMap<String, String>,
    name: &str,
    aliases: &[&str],
) -> Vec<String> {
    let missing = (!bodies.contains_key(name)).then(|| format!("no feature {name}"));
    let reached = reachable(bodies, name)
        .into_iter()
        .filter(|r| is_jev_http(r, &bodies[r], aliases))
        .map(|r| {
            format!(
                "{name} turns on the Jev HTTP client through {r}: {}",
                bodies[&r]
            )
        });
    missing.into_iter().chain(reached).collect()
}

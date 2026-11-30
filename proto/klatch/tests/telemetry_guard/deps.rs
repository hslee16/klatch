//! The dependency renames of a Cargo manifest (#1868): `web = { package = "ureq", .. }` makes `dep:web`, `web` and `web/x`
//! in a feature turn on `ureq`, so the feature check must know every name a crate goes by. A rename written in a way this
//! reader does not follow is reported, never skipped.

use std::collections::BTreeMap;

/// Which kind of table a line of a manifest is in.
enum Table {
    /// `[dependencies]`, `[build-dependencies]`, `[target.'cfg(..)'.dependencies]`, `[workspace.dependencies]` and the like.
    Dependencies,
    /// `[dependencies.NAME]` and the like: the table of the dependency `NAME`.
    Dependency(Result<String, ()>),
    Other,
}

const DEPENDENCIES: &str = "dependencies";

/// The table a header line (`[...]` or `[[...]]`) opens.
fn table_of(header: &str) -> Table {
    let inner = header.trim_matches(|c| c == '[' || c == ']').trim();
    if inner.ends_with(DEPENDENCIES) {
        return Table::Dependencies;
    }
    match inner.rfind("dependencies.") {
        Some(i) => Table::Dependency(key_of(&inner[i + DEPENDENCIES.len() + 1..])),
        None => Table::Other,
    }
}

/// A TOML key without its quotes: bare (letters, digits, `-`, `_`) or quoted without an escape.
fn key_of(raw: &str) -> Result<String, ()> {
    let raw = raw.trim();
    let quoted = ['"', '\'']
        .iter()
        .find_map(|q| raw.strip_prefix(*q).and_then(|r| r.strip_suffix(*q)));
    let bare = |k: &str| {
        !k.is_empty()
            && k.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    match quoted {
        Some(k) if !k.contains('\\') && !k.is_empty() => Ok(k.to_string()),
        None if bare(raw) => Ok(raw.to_string()),
        _ => Err(()),
    }
}

/// The value of the `package` key in `text`: the key must stand alone (after the start, `{`, `,`, `.` or a blank), be
/// followed by `=` and a quoted string without an escape.
fn package_value(text: &str) -> Option<String> {
    let (i, _) = text.match_indices("package").find(|(i, _)| {
        text[..*i]
            .chars()
            .next_back()
            .is_none_or(|c| "{,. \t".contains(c))
    })?;
    let rest = text[i + "package".len()..].trim_start().strip_prefix('=')?;
    let rest = rest.trim_start();
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let value = &rest[1..1 + rest[1..].find(quote)?];
    (!value.contains('\\')).then(|| value.to_string())
}

/// The rename on a line of a dependencies table: `NAME = { .. package = "P" .. }` or `NAME.package = "P"`.
fn rename_in_table(line: &str) -> Option<(String, String)> {
    let key_end = line.find(['=', '.'])?;
    let key = key_of(&line[..key_end]).ok()?;
    Some((key, package_value(&line[key_end..])?))
}

/// The rename a line in `table` makes: `None` when the line names no `package`, `Some(Err)` when it does in a way this
/// reader does not follow.
fn rename_on(table: &Table, line: &str) -> Option<Result<(String, String), ()>> {
    if line.starts_with('#') || !line.contains("package") {
        return None;
    }
    let found = match table {
        Table::Dependencies => rename_in_table(line),
        Table::Dependency(Ok(key)) => package_value(line)
            .filter(|_| line.starts_with("package"))
            .map(|p| (key.clone(), p)),
        Table::Dependency(Err(())) => None,
        Table::Other => return None,
    };
    Some(found.ok_or(()))
}

/// Every dependency rename of the manifest `toml`, from the name used in features to the crate (`package`), and the lines
/// that name a `package` in a dependency table in a way this reader does not follow.
pub fn renames_in(toml: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let mut table = Table::Other;
    let mut renames = BTreeMap::new();
    let mut unread = Vec::new();
    for line in toml.lines().map(str::trim) {
        if line.starts_with('[') {
            table = table_of(line);
            continue;
        }
        match rename_on(&table, line) {
            Some(Ok((key, package))) => {
                renames.insert(key, package);
            }
            Some(Err(())) => {
                unread.push(format!("a dependency rename the check cannot read: {line}"))
            }
            None => {}
        }
    }
    (renames, unread)
}

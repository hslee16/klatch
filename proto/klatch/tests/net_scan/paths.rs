//! Paths read from tokens: `use` trees expanded to full paths, `extern crate x as y`, inline paths however they are
//! spaced, the names a file gives a type, and associated calls on a type (`TcpStream::connect`).

use super::lex::{Tok, close_of, id, is_p, is_sep, next_p, tokenize, type_item_at};

/// One use of a path: its segments (`libc`, `socket`), the line, whether it ends in `*`, and the name it is given with
/// `as`.
#[derive(Debug, Clone, PartialEq)]
pub struct PathUse {
    pub segs: Vec<String>,
    pub line: usize,
    pub glob: bool,
    pub alias: Option<String>,
    /// Whether the path stands in a `use` or `extern crate` statement.
    pub import: bool,
    /// Whether the `use` statement it stands in is `pub` (a re-export another file may name).
    pub public: bool,
}

/// Whether `segs` starts with the segments of `prefix`.
pub(super) fn starts_with(segs: &[String], prefix: &[&str]) -> bool {
    segs.len() >= prefix.len() && segs.iter().zip(prefix).all(|(a, b)| a == b)
}

/// The import of a `use` tree with its segments, line, glob mark and alias.
fn import(segs: Vec<String>, line: usize, glob: bool, alias: Option<String>) -> PathUse {
    PathUse {
        segs,
        line,
        glob,
        alias,
        import: true,
        public: false,
    }
}

/// Expand the braces of a `use` tree opened at `open` with `prefix`; returns the index after the closing brace.
fn use_group(t: &[Tok], open: usize, prefix: &[String], out: &mut Vec<PathUse>) -> usize {
    let close = close_of(t, open);
    let mut j = open + 1;
    while j < close {
        j = use_tree(t, j, prefix, out);
        if is_p(t, j, ',') {
            j += 1;
        }
    }
    close + 1
}

/// The name given with `as` at `k`, if any, and the index after it.
fn use_alias(t: &[Tok], k: usize) -> (Option<String>, usize) {
    if id(t, k) == Some("as") {
        (id(t, k + 1).map(str::to_string), k + 2)
    } else {
        (None, k)
    }
}

/// Expand one `use` tree that starts at `k` (after `use`, or after a `,` or `{` inside one) with `prefix`; returns the
/// index after the tree.
fn use_tree(t: &[Tok], mut k: usize, prefix: &[String], out: &mut Vec<PathUse>) -> usize {
    let mut segs: Vec<String> = prefix.to_vec();
    let line = t.get(k).map_or(0, |x| x.line);
    if is_sep(t, k) {
        k += 2; // a leading `::`
    }
    loop {
        if is_p(t, k, '{') {
            return use_group(t, k, &segs, out);
        }
        if is_p(t, k, '*') {
            out.push(import(segs, line, true, None));
            return k + 1;
        }
        let Some(name) = id(t, k) else { return k + 1 };
        k += 1;
        // `{self}` or `{self as x}` is the prefix itself
        if name != "self" {
            segs.push(name.to_string());
        }
        if is_sep(t, k) {
            k += 2;
            continue;
        }
        let (alias, after) = use_alias(t, k);
        out.push(import(segs, line, false, alias));
        return after;
    }
}

/// Every path of the source (see `paths`), from the source text.
pub fn path_uses(src: &str) -> Vec<PathUse> {
    paths(&tokenize(src))
}

/// `extern crate name` or `extern crate name as alias` at `k` (the `extern`), if it names a crate.
fn extern_crate(t: &[Tok], k: usize) -> Option<PathUse> {
    let name = id(t, k + 2)?;
    let alias = (id(t, k + 3) == Some("as"))
        .then(|| id(t, k + 4).map(str::to_string))
        .flatten();
    Some(import(vec![name.to_string()], t[k].line, false, alias))
}

/// Whether the identifier at `k` is the tail of a longer path (`a :: k`, or `$a :: k` in a macro).
fn continues_path(t: &[Tok], k: usize) -> bool {
    k >= 3 && is_sep(t, k - 2) && (id(t, k - 3).is_some() || is_p(t, k - 3, '$'))
}

/// The segments of the inline path whose first segment `first` is at `k`, and the index after the path. A segment a macro
/// fills in reads as `$name`.
fn inline_segs(t: &[Tok], k: usize, first: &str) -> (Vec<String>, usize) {
    let mut segs = vec![first.to_string()];
    let mut j = k + 1;
    while is_sep(t, j) {
        if let Some(n) = id(t, j + 2) {
            segs.push(n.to_string());
            j += 3;
        } else if let (true, Some(n)) = (is_p(t, j + 2, '$'), id(t, j + 3)) {
            segs.push(format!("${n}"));
            j += 4;
        } else {
            break;
        }
    }
    (segs, j)
}

/// Every path in the source: the `use` trees expanded to full paths, `extern crate x as y`, and the paths written inline
/// (`libc::socket`, `:: libc :: socket`, `l::socket`).
pub fn paths(t: &[Tok]) -> Vec<PathUse> {
    let mut out = Vec::new();
    let mut k = 0;
    while k < t.len() {
        k = path_at(t, k, &mut out);
    }
    out
}

/// Read the paths that start at token `k` into `out`: a `use` statement, an `extern crate`, or an inline path. Returns
/// the index to read on from.
fn path_at(t: &[Tok], k: usize, out: &mut Vec<PathUse>) -> usize {
    match id(t, k) {
        Some("use") if k == 0 || !is_p(t, k - 1, '.') => use_at(t, k, out),
        Some("extern") if id(t, k + 1) == Some("crate") => {
            out.extend(extern_crate(t, k));
            k + 3
        }
        Some(first) if !continues_path(t, k) => inline_path_at(t, k, first, out),
        _ => k + 1,
    }
}

/// The imports of the `use` statement at `k`, marked `public` when it is a `pub` one (a re-export). Returns the index of
/// its end.
fn use_at(t: &[Tok], k: usize, out: &mut Vec<PathUse>) -> usize {
    let end = next_p(t, k, ';').unwrap_or(t.len());
    let before = out.len();
    use_tree(&t[..end], k + 1, &[], out);
    let public = k > 0 && (id(t, k - 1) == Some("pub") || is_p(t, k - 1, ')'));
    out[before..].iter_mut().for_each(|p| p.public = public);
    end
}

/// The inline path `a :: b :: c` that starts at `k` with `first` (not the tail of a longer one), if it has two segments. A
/// crate or module name a macro fills in reads as `$name`. Returns the index after it.
fn inline_path_at(t: &[Tok], k: usize, first: &str, out: &mut Vec<PathUse>) -> usize {
    let (mut segs, after) = inline_segs(t, k, first);
    if segs.len() > 1 {
        if k > 0 && is_p(t, k - 1, '$') {
            segs[0] = format!("${first}");
        }
        out.push(PathUse {
            segs,
            line: t[k].line,
            glob: false,
            alias: None,
            import: false,
            public: false,
        });
    }
    after
}

/// The index of `method` when the type name at `k` (also written `<T>`) is followed by `::method`.
pub(super) fn assoc_method_at(t: &[Tok], k: usize, method: &str) -> Option<usize> {
    let after = if is_p(t, k + 1, '>') { k + 2 } else { k + 1 };
    (is_sep(t, after) && id(t, after + 2) == Some(method)).then_some(after + 2)
}

/// The lines where `ty` (one of `types`, also written `<ty>`) is followed by `::method`, with any spacing and over any
/// number of lines: `TcpStream::connect`, `<TcpListener>::bind`, `loopback::Stream :: connect`.
pub fn assoc_calls(src: &str, types: &[&str], method: &str) -> Vec<usize> {
    let t = tokenize(src);
    (0..t.len())
        .filter(|&k| id(&t, k).is_some_and(|name| types.contains(&name)))
        .filter(|&k| assoc_method_at(&t, k, method).is_some())
        .map(|k| t[k].line)
        .collect()
}

/// A name `use path::T as X` gives one of the `known` names, if it is new.
fn import_alias<'a>(p: &'a PathUse, known: &[String]) -> Option<&'a String> {
    let (last, alias) = (p.segs.last()?, p.alias.as_ref()?);
    (p.import && !p.glob && known.contains(last) && !known.contains(alias)).then_some(alias)
}

/// The name of a `type X = ...;` item at `k` whose definition names one of the `known` names, if the name is new.
fn type_alias_at<'a>(t: &'a [Tok], k: usize, known: &[String]) -> Option<&'a str> {
    if !type_item_at(t, k) {
        return None;
    }
    let name = id(t, k + 1)?;
    let eq = (k + 2..t.len()).find(|&j| is_p(t, j, '=') || is_p(t, j, ';'))?;
    if !is_p(t, eq, '=') {
        return None;
    }
    let end = next_p(t, eq, ';')?;
    let names_known = (eq..end).any(|j| id(t, j).is_some_and(|x| known.iter().any(|y| y == x)));
    (names_known && !known.iter().any(|y| y == name)).then_some(name)
}

/// One pass over the imports and the `type` items: every new alias is added to `known` and `aliases`. Whether any was.
fn alias_pass(
    t: &[Tok],
    imports: &[PathUse],
    known: &mut Vec<String>,
    aliases: &mut Vec<String>,
) -> bool {
    let before = aliases.len();
    for p in imports {
        if let Some(alias) = import_alias(p, known) {
            known.push(alias.clone());
            aliases.push(alias.clone());
        }
    }
    for k in 0..t.len() {
        if let Some(name) = type_alias_at(t, k, known) {
            known.push(name.to_string());
            aliases.push(name.to_string());
        }
    }
    aliases.len() > before
}

/// The names this file gives the socket types in `types`: `use path::T as X`, `type X = path::T;` (any type whose
/// definition names one), and an alias of an alias, to a fixed point. Only the file itself is read: an alias another
/// file defines and re-exports is a known gap (#1787).
pub fn type_aliases(src: &str, types: &[&str]) -> Vec<String> {
    let t = tokenize(src);
    let imports = paths(&t);
    let mut known: Vec<String> = types.iter().map(|x| x.to_string()).collect();
    let mut aliases: Vec<String> = Vec::new();
    while alias_pass(&t, &imports, &mut known, &mut aliases) {}
    aliases
}

/// `assoc_calls` for `types` and for every name the file gives them (see `type_aliases`).
pub fn assoc_calls_aliased(src: &str, types: &[&str], method: &str) -> Vec<usize> {
    let aliases = type_aliases(src, types);
    let mut all: Vec<&str> = types.to_vec();
    all.extend(aliases.iter().map(String::as_str));
    assoc_calls(src, &all, method)
}

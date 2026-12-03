//! The second, cheap scan of the echo guard (#1806): a `.display()` inside a message.
//!
//! `Path::display` writes control, bidi and invisible characters as they are, so a path that reaches a terminal through it
//! can set a title, clear the screen or reorder the text after it (#1796). The full echo guard reads `proto/klatch` error
//! sinks only and follows values; this one needs no data flow. In production code (no `#[cfg(test)]` item) of both
//! `proto/klatch/src` and `proto/klatch-server/src`, a `.display()` (or `Path::display(..)`) inside `format!`, `bail!`,
//! `anyhow!`, `print!`, `println!`, `eprint!`, `eprintln!`, `write!`, `writeln!`, a log macro or the arguments of
//! `with_context` / `context` must be listed in `echo_guard_display_allowed.tsv` with the reason it is safe, or become
//! `shown_path(..)`. An entry is keyed by the file, the function and the exact format string, and one that matches no
//! use fails the test, as the allowlist of the echo guard does.

use super::allowlist::source_files;
use super::items::Items;
use super::lex::Tok;
use super::rules::FORMAT_MACROS;
use super::tokens::Code;
use std::path::{Path, PathBuf};

/// A call whose arguments are read as message text besides the format macros: `.with_context(|| ..)`, `.context(..)`.
const CONTEXT_CALLS: &[&str] = &["with_context", "context"];

/// A `.display()` in a message.
#[derive(Debug, PartialEq)]
pub(super) struct DisplayUse {
    pub file: String,
    pub func: String,
    /// The macro or call it is an argument of.
    pub sink: String,
    /// The first string literal of that macro or call (its format string), empty when there is none.
    pub template: String,
}

/// Every `.display()` in a message of `src` (test items left out).
pub(super) fn display_uses(file: &str, src: &str) -> Vec<DisplayUse> {
    let code = Code::read(src);
    let items = Items::read(&code);
    // the macros and calls whose arguments are message text: (name, open, close)
    let mut sinks: Vec<(&str, usize, usize)> = Vec::new();
    for k in 0..code.len() {
        let Some(name) = code.id(k) else { continue };
        let open = if FORMAT_MACROS.contains(&name)
            && code.p(k + 1, '!')
            && ['(', '[', '{'].iter().any(|c| code.p(k + 2, *c))
        {
            k + 2
        } else if CONTEXT_CALLS.contains(&name) && code.prev_p(k, '.') && code.p(k + 1, '(') {
            k + 1
        } else {
            continue;
        };
        sinks.push((name, open, code.close(open)));
    }
    let mut out = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for k in 0..code.len() {
        if !is_display_call(&code, k) {
            continue;
        }
        // the innermost message the call is an argument of: a `format!` in a `with_context` is the `format!`'s
        let Some((i, (name, open, close))) = sinks
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, (_, open, close))| *open < k && k < *close)
            .min_by_key(|(_, (_, open, close))| close - open)
        else {
            continue;
        };
        // one use per message, however many paths it holds
        if seen.contains(&i) {
            continue;
        }
        seen.push(i);
        let template = code.t[open + 1..close]
            .iter()
            .find_map(|t| match t {
                Tok::Str(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_default();
        out.push(DisplayUse {
            file: file.to_string(),
            func: items.func_at(k),
            sink: name.to_string(),
            template,
        });
    }
    out
}

/// Whether the token at `k` is `display` called on a path: `.display()`, or `Path::display(..)`.
fn is_display_call(code: &Code, k: usize) -> bool {
    code.id(k) == Some("display")
        && ((code.prev_p(k, '.') && code.p(k + 1, '(') && code.p(k + 2, ')'))
            || (k >= 2 && code.p(k - 1, ':') && code.p(k - 2, ':') && code.p(k + 1, '(')))
}

/// The tab-separated entries: `file<TAB>function<TAB>format string (Debug form)<TAB>reason`.
const ALLOWED_TSV: &str = include_str!("../echo_guard_display_allowed.tsv");

fn entries() -> Vec<[&'static str; 4]> {
    ALLOWED_TSV
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(
                f.len(),
                4,
                "a line of echo_guard_display_allowed.tsv needs four tab-separated fields: {l}"
            );
            [f[0], f[1], f[2], f[3]]
        })
        .collect()
}

fn matches(u: &DisplayUse, e: &[&str; 4]) -> bool {
    u.file == e[0] && u.func == e[1] && format!("{:?}", u.template) == e[2]
}

/// `proto/`, the directory both crates are under.
fn proto_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The crates read, as their directory under `proto/`.
const CRATES: &[&str] = &["klatch", "klatch-server"];

/// The production sources of both crates: (path relative to `proto/` with `/` separators, text).
fn scanned() -> Vec<(String, String)> {
    let proto = proto_dir();
    let mut out = Vec::new();
    for c in CRATES {
        let mut files = Vec::new();
        source_files(&proto.join(c).join("src"), &mut files);
        assert!(!files.is_empty(), "no source files in {c}");
        for f in files {
            let rel = f
                .strip_prefix(&proto)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, std::fs::read_to_string(&f).unwrap()));
        }
    }
    out
}

fn all_uses() -> Vec<DisplayUse> {
    scanned()
        .iter()
        .flat_map(|(f, s)| display_uses(f, s))
        .collect()
}

fn uses(src: &str) -> Vec<DisplayUse> {
    display_uses("klatch/src/x.rs", src)
}

#[test]
fn no_path_display_reaches_a_message_unlisted() {
    let es = entries();
    let found: Vec<String> = all_uses()
        .iter()
        .filter(|u| !es.iter().any(|e| matches(u, e)))
        .map(|u| {
            format!(
                "{}\t{}\t{:?}\twhy  ({})",
                u.file, u.func, u.template, u.sink
            )
        })
        .collect();
    assert!(
        found.is_empty(),
        "a `.display()` is formatted into a message; use `shown_path(..)`, or if the text is never shown add the site to \
         echo_guard_display_allowed.tsv with the reason:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_display_allowlist_holds_no_unused_entry_and_every_entry_has_a_reason() {
    let found = all_uses();
    for e in entries() {
        assert!(
            found.iter().any(|u| matches(u, &e)),
            "an entry matches no use (remove it): {e:?}"
        );
        assert!(
            e[3].trim().len() > 5 && e[3] != "why",
            "an entry needs a reason: {e:?}"
        );
    }
}

const FLAGGED: &[(&str, &str)] = &[
    (
        "format",
        "fn f(p: &Path) -> String { format!(\"at {}\", p.display()) }",
    ),
    (
        "bail",
        "fn f(p: &Path) -> Result<()> { bail!(\"no {}\", p.display()) }",
    ),
    (
        "anyhow",
        "fn f(p: &Path) -> Error { anyhow!(\"no {}\", p.display()) }",
    ),
    (
        "eprintln",
        "fn f(p: &Path) { eprintln!(\"no {}\", p.display()); }",
    ),
    (
        "eprint",
        "fn f(p: &Path) { eprint!(\"no {}\", p.display()); }",
    ),
    (
        "println",
        "fn f(p: &Path) { println!(\"at {}\", p.display()); }",
    ),
    (
        "print",
        "fn f(p: &Path) { print!(\"at {}\", p.display()); }",
    ),
    (
        "write",
        "fn f(w: &mut W, p: &Path) { write!(w, \"at {}\", p.display()).ok(); }",
    ),
    (
        "writeln",
        "fn f(w: &mut W, p: &Path) { writeln!(w, \"at {}\", p.display()).ok(); }",
    ),
    (
        "panic",
        "fn f(p: &Path) { panic!(\"at {}\", p.display()); }",
    ),
    (
        "a log macro",
        "fn f(p: &Path) { tracing::warn!(\"at {}\", p.display()); }",
    ),
    (
        "a log field",
        "fn f(p: &Path) { tracing::info!(path = %p.display(), \"opened\"); }",
    ),
    (
        "an inline joined path",
        "fn f(d: &Path) -> String { format!(\"at {}\", d.join(\"a\").display()) }",
    ),
    (
        "a path call",
        "fn f(p: &Path) -> String { format!(\"at {}\", Path::display(p)) }",
    ),
    (
        "a display to_string",
        "fn f(p: &Path) -> String { format!(\"at {}\", p.display().to_string()) }",
    ),
    (
        "a with_context closure",
        "fn f(p: &Path) -> Result<()> { g().with_context(|| p.display().to_string()) }",
    ),
    (
        "a context argument",
        "fn f(p: &Path) -> Result<()> { g().context(p.display().to_string()) }",
    ),
    (
        "a mod that is cfg(not(test))",
        "#[cfg(not(test))]\nmod m { fn f(p: &Path) -> String { format!(\"{}\", p.display()) } }",
    ),
    (
        "code after a test item",
        "#[cfg(test)]\nmod t { fn a() {} }\nfn f(p: &Path) -> String { format!(\"{}\", p.display()) }",
    ),
];

const NOT_FLAGGED: &[(&str, &str)] = &[
    (
        "a shown path",
        "fn f(p: &Path) -> String { format!(\"at {}\", shown_path(p)) }",
    ),
    (
        "a display outside a message",
        "fn f(p: &Path) -> String { p.display().to_string() }",
    ),
    (
        "a method of another name",
        "fn f(p: &P) -> String { format!(\"{}\", p.displayed()) }",
    ),
    (
        "a field of that name",
        "fn f(p: &P) -> String { format!(\"{}\", p.display) }",
    ),
    (
        "a display with an argument",
        "fn f(p: &P) -> String { format!(\"{}\", p.display(1)) }",
    ),
    (
        "a string that says it",
        "fn f() -> String { format!(\"call {}\", \"p.display()\") }",
    ),
    (
        "a comment that says it",
        "fn f(p: &Path) -> String { format!(\"{}\", p.name()) } // p.display()",
    ),
    (
        "a cfg(test) module",
        "#[cfg(test)]\nmod t { fn f(p: &Path) -> String { format!(\"{}\", p.display()) } }",
    ),
    (
        "a cfg(test) function",
        "#[cfg(test)]\nfn f(p: &Path) -> String { format!(\"{}\", p.display()) }",
    ),
    (
        "a file that is test code",
        "#![cfg(test)]\nfn f(p: &Path) -> String { format!(\"{}\", p.display()) }",
    ),
    (
        "a name that only ends like a macro",
        "fn f(p: &Path) { myformat!(\"{}\", p.display()); }",
    ),
];

#[test]
fn the_display_scan_flags_each_planted_use() {
    for (what, src) in FLAGGED {
        assert!(!uses(src).is_empty(), "not flagged: {what}");
    }
}

#[test]
fn the_display_scan_leaves_each_safe_shape() {
    for (what, src) in NOT_FLAGGED {
        assert!(uses(src).is_empty(), "flagged: {what}: {:?}", uses(src));
    }
}

#[test]
fn a_use_is_reported_with_its_function_sink_and_format_string() {
    let src = "fn outer(p: &Path) -> String { format!(\"at {}\", p.display()) }\nfn other(p: &Path) { eprintln!(\"gone {}\", p.display()); }";
    assert_eq!(
        uses(src),
        [
            DisplayUse {
                file: "klatch/src/x.rs".into(),
                func: "outer".into(),
                sink: "format".into(),
                template: "at {}".into()
            },
            DisplayUse {
                file: "klatch/src/x.rs".into(),
                func: "other".into(),
                sink: "eprintln".into(),
                template: "gone {}".into()
            },
        ]
    );
}

#[test]
fn a_display_in_a_format_inside_with_context_is_one_use_of_the_innermost_sink() {
    let src =
        "fn f(p: &Path) -> Result<()> { g().with_context(|| format!(\"open {}\", p.display())) }";
    let u = uses(src);
    assert_eq!(u.len(), 1, "{u:?}");
    assert_eq!(
        (u[0].sink.as_str(), u[0].template.as_str()),
        ("format", "open {}")
    );
}

#[test]
fn two_displays_of_one_message_are_one_use() {
    let src = "fn f(a: &Path, b: &Path) -> String { format!(\"{} {}\", a.display(), b.display()) }";
    assert_eq!(uses(src).len(), 1);
}

#[test]
fn both_crates_are_read_and_a_test_module_is_not() {
    let files: Vec<String> = scanned().into_iter().map(|(f, _)| f).collect();
    for want in [
        "klatch/src/lib.rs",
        "klatch/src/codex/hooks.rs",
        "klatch-server/src/daemon.rs",
        "klatch-server/src/shown_path.rs",
    ] {
        assert!(files.iter().any(|f| f == want), "not read: {want}");
    }
    assert!(
        !files
            .iter()
            .any(|f| f.ends_with("shown_path_tests.rs") || f.ends_with("daemon_tests.rs"))
    );
    assert!(files.len() > 100, "only {} files read", files.len());
}

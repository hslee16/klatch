//! The installer's own rules (#1864, #1869): it fetches only through its `fetch` and `fetch_stdout` helpers, each defined
//! by one of the exact lines below, and every call hands them `"$BASE/..."` or a literal GitHub url; `BASE` is set once,
//! by the exact line below, and only read after that. A scheme-less url (curl reads a bare host as `http://`), a second
//! `BASE`, a new curl or wget line, or a command built at run time with `eval` is refused. The quoting the shell removes
//! is removed first, so `c""url` and `f"etch"` are read as what they run.

use super::fetch_lines::{Scope, dequoted, document_problems, word_at};
use super::installer::{GITHUB_HOSTS, HTTPS_ARM};

/// The only lines of the installer that may name curl or wget.
const CLIENT_LINES: &[&str] = &[
    "if command -v curl >/dev/null 2>&1; then",
    "fetch() { curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL \"$1\" -o \"$2\"; }",
    "fetch_stdout() { curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL \"$1\"; }",
    "die \"needs curl (wget is not supported); install curl and run this again\"",
];

/// The commands the script opens with, exactly and in order (#1884): the settings, the helpers, the one check that the
/// base url is plain https (its every arm, its failing branch and its unconditional call at the top level) and the
/// curl definitions that follow it. Nothing can be wrapped around, moved in front of, or slipped between these lines
/// (a heredoc, `if false`, an uncalled function, a `die` that returns, an arm that lets http through) without the
/// script no longer opening with them. wget is not here: it is refused wherever it appears.
const PRELUDE: &[&str] = &[
    "set -eu",
    "REPO=\"hslee16/klatch\"",
    BASE_LINE,
    "DEST=\"${KLATCH_INSTALL_DIR:-$HOME/.local/bin}\"",
    "say() { printf '%s\\n' \"$*\"; }",
    "die() { printf 'klatch install: %s\\n' \"$*\" >&2; exit 1; }",
    "require_https_base() {",
    "case \"$BASE\" in",
    "*[[:space:][:cntrl:]@\\\\]*) die \"the download base must be a plain https url, not $BASE\" ;;",
    HTTPS_ARM,
    "*) die \"the download base must be an https url, not $BASE\" ;;",
    "esac",
    "}",
    "require_https_base",
    "if command -v curl >/dev/null 2>&1; then",
    "fetch() { curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL \"$1\" -o \"$2\"; }",
    "fetch_stdout() { curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL \"$1\"; }",
    "else",
    "die \"needs curl (wget is not supported); install curl and run this again\"",
    "fi",
];

/// The one line that sets `BASE`.
const BASE_LINE: &str =
    "BASE=\"${KLATCH_INSTALL_BASE_URL:-https://github.com/$REPO/releases/download}\"";

/// How the url a fetch helper is handed must start.
const FETCH_URLS: &[&str] = &[
    "\"$BASE/",
    "\"https://github.com/",
    "\"https://api.github.com/",
];

const HELPERS: &[&str] = &["fetch", "fetch_stdout"];

const INSTALLER: Scope<'static> = Scope {
    path: "install.sh",
    hosts: GITHUB_HOSTS,
    loopback: false,
    whole: true,
};

/// The commands of the script that the shell runs, each with the number of its first line: a line ending in a backslash
/// is joined to the next as the shell joins them (what is left of the next line stays as written, so `cu\` then `rl` is
/// `curl` and `cu\` then `  rl` is two words), a comment line never continues, and blank lines and comments are dropped.
fn code_lines(script: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut start = 0;
    for (i, raw) in script.lines().enumerate() {
        if current.is_empty() {
            start = i + 1;
            if raw.trim_start().starts_with('#') {
                continue;
            }
        }
        match raw.strip_suffix('\\') {
            Some(head) => current.push_str(head),
            None => {
                current.push_str(raw);
                let line = std::mem::take(&mut current);
                let line = line.trim();
                if !line.is_empty() {
                    out.push((start, line.to_string()));
                }
            }
        }
    }
    let rest = current.trim();
    if !rest.is_empty() {
        out.push((start, rest.to_string()));
    }
    out
}

/// The calls of the fetch helpers on `line` whose url does not start as `FETCH_URLS` says, counted on the line with its
/// quoting removed against the well-formed calls on the line as written.
fn bad_fetch_calls(line: &str) -> bool {
    let plain = dequoted(line);
    HELPERS.iter().any(|helper| {
        let written = word_at(&plain, helper).len();
        let good = word_at(line, helper)
            .into_iter()
            .filter(|i| {
                let after = &line[i + helper.len()..];
                after
                    .strip_prefix(' ')
                    .is_some_and(|arg| FETCH_URLS.iter().any(|u| arg.starts_with(u)))
            })
            .count();
        written != good
    })
}

/// Whether `line`, its quoting removed, names `BASE` other than as `$BASE` or `${BASE}`: an assignment (`BASE=`,
/// `read BASE`, `${BASE:=..}`) or anything else that could set it.
fn touches_base(line: &str) -> bool {
    let plain = dequoted(line);
    word_at(&plain, "BASE").into_iter().any(|i| {
        let read = plain[..i].ends_with('$')
            || (plain[..i].ends_with("${") && plain[i + 4..].starts_with('}'));
        !read
    })
}

/// What is wrong with one line of the installer, numbered `n`, other than how it sets `BASE`: a curl or wget line that is
/// not one of its own, a fetch call with any other url, or `eval`.
fn line_problems(n: usize, line: &str) -> Vec<String> {
    let plain = dequoted(line);
    let lower = plain.to_ascii_lowercase();
    let own = CLIENT_LINES.contains(&line);
    let names_client = ["curl", "wget"]
        .iter()
        .any(|w| !word_at(&lower, w).is_empty());
    let checks = [
        (
            names_client && !own,
            "a curl or wget line that is not the installer's own",
        ),
        (
            !own && bad_fetch_calls(line),
            "a fetch of a url that is not $BASE or GitHub's",
        ),
        (
            line != BASE_LINE && touches_base(line),
            "BASE is set or named other than by its one line",
        ),
        (
            !word_at(&lower, "eval").is_empty(),
            "eval builds a command the check cannot read",
        ),
    ];
    checks
        .iter()
        .filter(|(bad, _)| *bad)
        .map(|(_, what)| format!("install.sh:{n}: {what}: {line}"))
        .collect()
}

/// What is wrong with how the installer fetches: `line_problems` of each line, and `BASE` set other than once by its own
/// line.
fn call_problems(script: &str) -> Vec<String> {
    let mut out: Vec<String> = code_lines(script)
        .iter()
        .flat_map(|(n, l)| line_problems(*n, l))
        .collect();
    let bases = code_lines(script)
        .iter()
        .filter(|(_, l)| l == BASE_LINE)
        .count();
    if bases != 1 {
        out.push(format!(
            "install.sh sets BASE by its line {bases} times, not once"
        ));
    }
    let lines = code_lines(script);
    let opening: Vec<&str> = lines
        .iter()
        .take(PRELUDE.len())
        .map(|(_, l)| l.as_str())
        .collect();
    if opening != PRELUDE {
        out.push(
            "install.sh does not open with its pinned prelude (settings, helpers, the https check of BASE and its call, the curl definitions)"
                .to_string(),
        );
    }
    out
}

/// What is wrong with the installer script as a whole: its urls (every one, with GitHub's two hosts), the options and
/// client names of its fetch lines, any proxy variable or client configuration it names, and how it fetches.
pub fn installer_problems(script: &str) -> Vec<String> {
    let mut out = document_problems(script, &INSTALLER);
    out.extend(call_problems(script));
    out
}

/// #1926: the installer's own client lines are curl's; the one mention of wget is the `die` message that says it is not
/// supported. Admitting a wget line to the list would let a wget fetcher through the prelude's pin of the list.
#[test]
fn the_installers_own_client_lines_name_wget_only_in_the_refusal_message() {
    let naming: Vec<&&str> = CLIENT_LINES
        .iter()
        .filter(|l| !word_at(&l.to_ascii_lowercase(), "wget").is_empty())
        .collect();
    assert_eq!(naming.len(), 1, "{naming:?}");
    assert!(naming[0].starts_with("die \""), "{naming:?}");
}

//! The pipe-into-a-shell rule (#1863): no document tells anyone to run a download without reading it first. A line is
//! refused when a stage of a pipeline after a fetch runs a shell or an interpreter (however the pipe is spaced, `|&`
//! included, behind `sudo` or `env`, by path or with a version), or when a shell is handed a fetch's output through
//! `$(..)`, `<(..)` or backquotes. A fetch is a stage that names curl, wget or a `fetch` helper, or holds a url. The first
//! rule's substring test is kept as a floor, so nothing it refused is accepted (it also refuses `| sha256sum` and
//! `|| sh`, which no document holds).

use super::fetch_lines::{dequoted, joined_lines, word_at};

/// The documents and scripts the rule reads.
pub const PIPE_CHECKED_DOCS: &[&str] = &[
    "README.md",
    "UNINSTALL.md",
    "RELEASING.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "proto/klatch-server/README.md",
    "release/RELEASE-NOTES.template.md",
    "install/install.sh",
    "install/test-install.sh",
];

/// The programs that run what they are given as a script.
const RUNNERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "mksh",
    "fish",
    "csh",
    "tcsh",
    "ash",
    "busybox",
    "python",
    "perl",
    "ruby",
    "node",
    "php",
    "lua",
    "pwsh",
    "powershell",
    "source",
    "eval",
];

const FETCHERS: &[&str] = &["curl", "wget", "fetch"];

/// `word` without the punctuation a shell reads around a command name: `(sh)`, `sh;`, `>(sh)`, `sh&`.
fn trimmed(word: &str) -> &str {
    word.trim_start_matches(['(', '>', '<'])
        .trim_end_matches([')', ';', '&'])
}

/// Whether `word` runs a script: a `RUNNERS` name, by path or with a version (`/bin/sh`, `python3.12`), or the shell
/// variable `$SHELL`.
fn is_runner(word: &str) -> bool {
    let word = trimmed(word);
    if matches!(word, "$SHELL" | "${SHELL}") {
        return true;
    }
    let plain = dequoted(word);
    let name = plain.rsplit('/').next().unwrap_or("");
    let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    RUNNERS.contains(&bare)
}

/// Whether a stage of a pipeline fetches something.
fn fetches(stage: &str) -> bool {
    let plain = dequoted(stage);
    stage.contains("://") || FETCHERS.iter().any(|f| !word_at(&plain, f).is_empty())
}

/// Whether a stage runs a script: any of its words is a runner, it starts with `.`, or `sudo` is asked for a shell
/// (`sudo -s`, `sudo su`).
fn runs_a_script(stage: &str) -> bool {
    let words: Vec<&str> = stage
        .trim_start_matches('&')
        .split_ascii_whitespace()
        .map(trimmed)
        .collect();
    let sudo_shell = words
        .windows(2)
        .any(|w| dequoted(w[0]) == "sudo" && matches!(w[1], "-s" | "-i" | "su"));
    words.first() == Some(&".") || sudo_shell || words.iter().any(|w| is_runner(w))
}

/// The stages of the pipelines of `line`: split on each `|` that is not part of `||`.
fn stages(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = line.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        let lone =
            *b == b'|' && bytes.get(i + 1) != Some(&b'|') && (i == 0 || bytes[i - 1] != b'|');
        if lone {
            out.push(&line[start..i]);
            start = i + 1;
        }
    }
    out.push(&line[start..]);
    out
}

/// Whether a stage after the first fetch of a pipeline runs a script.
fn piped_into_a_runner(line: &str) -> bool {
    let stages = stages(line);
    stages
        .iter()
        .position(|s| fetches(s))
        .is_some_and(|first| stages[first + 1..].iter().any(|s| runs_a_script(s)))
}

/// `inner` without the leading `command`, `builtin` and backslashes that still run the program that follows.
fn bare_command(inner: &str) -> &str {
    let mut rest = inner.trim_start().trim_start_matches('\\');
    while let Some(next) = ["command ", "builtin "]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
    {
        rest = next.trim_start().trim_start_matches('\\');
    }
    rest
}

/// Whether `line` hands a fetch's output to a runner (`.` and `source` included) through `$(..)`, `<(..)` or
/// backquotes.
fn substituted_into_a_runner(line: &str) -> bool {
    let substituted = ["$(", "<(", "`"].iter().any(|open| {
        line.match_indices(open).any(|(i, _)| {
            let inner = bare_command(&line[i + open.len()..]);
            FETCHERS
                .iter()
                .any(|f| word_at(inner, f).first() == Some(&0))
        })
    });
    substituted
        && line
            .split_ascii_whitespace()
            .any(|w| w == "." || is_runner(w))
}

/// The first rule (#1847): a line that says curl or wget and holds `| sh`, `| bash`, `|sh` or `|bash`.
fn first_rule(line: &str) -> bool {
    let piped = ["| sh", "| bash", "|sh", "|bash"]
        .iter()
        .any(|p| line.contains(p));
    piped && (line.contains("curl") || line.contains("wget"))
}

/// Whether a line fetches a script and runs it without reading it first.
///
/// The line is read as the shell reads it once its continuations are joined (`joined_lines`).
pub fn pipes_a_download_into_a_shell(line: &str) -> bool {
    first_rule(line) || piped_into_a_runner(line) || substituted_into_a_runner(line)
}

/// The commands of `text`, continuations joined as the shell joins them, that fetch a script and run it unread.
pub fn lines_piping_a_download(text: &str) -> Vec<String> {
    joined_lines(text)
        .into_iter()
        .filter(|l| pipes_a_download_into_a_shell(l))
        .collect()
}

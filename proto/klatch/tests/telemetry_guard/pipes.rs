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
    "yash",
    "elvish",
    "xonsh",
    "busybox",
    "python",
    "perl",
    "ruby",
    "node",
    "deno",
    "bun",
    "php",
    "lua",
    "tclsh",
    "osascript",
    "pwsh",
    "powershell",
    "source",
    "eval",
];

const FETCHERS: &[&str] = &["curl", "wget", "fetch"];

/// The programs that run the script `-f` names.
const AWKS: &[&str] = &["awk", "gawk", "mawk", "nawk"];

/// The shell variables that hold a shell: `$SHELL` and `$BASH` anywhere in a stage, `$0` only as the command.
const SHELL_VARIABLES: &[&str] = &["SHELL", "BASH"];

/// The options of sudo that take a value, short (one letter) and long.
const SUDO_VALUE_SHORT: &str = "uCDgphRTUrt";
const SUDO_VALUE_LONG: &[&str] = &[
    "user",
    "group",
    "host",
    "prompt",
    "chdir",
    "chroot",
    "role",
    "type",
    "close-from",
    "other-user",
    "command-timeout",
];

/// Words in front of a name that only look it up (`command -v curl`, `which curl`): not a run.
const LOOKUPS: &[&str] = &["-v", "-V", "which", "type", "whence"];

/// `word` without the punctuation a shell reads around a command name: `(sh)`, `sh;`, `>(sh)`, `sh&`.
fn trimmed(word: &str) -> &str {
    word.trim_start_matches(['(', '>', '<'])
        .trim_end_matches([')', ';', '&'])
}

/// The program a word names: its quoting removed, in lower case, without its directory.
fn program(word: &str) -> String {
    let plain = dequoted(word).to_ascii_lowercase();
    plain.rsplit('/').next().unwrap_or("").to_string()
}

/// The shell variable `word` (its quoting removed) is, if it is `$NAME`, `${NAME}` or `${NAME:-x}`.
fn variable_of(word: &str) -> Option<String> {
    let rest = dequoted(word).strip_prefix('$')?.to_string();
    let name = match rest.strip_prefix('{') {
        Some(inner) => inner.split(['}', ':', '-', '=', '+', '?']).next()?,
        None => &rest,
    };
    Some(name.to_string())
}

/// Whether `word` runs a script: a `RUNNERS` name, in any case, by path or with a version (`/bin/sh`, `python3.12`), or
/// the shell variable `$SHELL` or `$BASH`.
fn is_runner(word: &str) -> bool {
    let word = trimmed(word);
    if variable_of(word).is_some_and(|v| SHELL_VARIABLES.contains(&v.as_str())) {
        return true;
    }
    let name = program(word);
    let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    RUNNERS.contains(&bare)
}

/// Whether a stage of a pipeline fetches something.
fn fetches(stage: &str) -> bool {
    let plain = dequoted(stage).to_ascii_lowercase();
    stage.contains("://") || FETCHERS.iter().any(|f| !word_at(&plain, f).is_empty())
}

/// Whether the words that follow `sudo` ask it for a shell: `-s`, `-i`, `--shell`, `--login` (alone or among other
/// options, a value-taking option skipped with its value), or `su` as the command.
fn sudo_asks_for_a_shell(after: &[&str]) -> bool {
    let mut words = after.iter().map(|w| dequoted(w));
    while let Some(word) = words.next() {
        if let Some(long) = word.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or("");
            if matches!(name, "shell" | "login") {
                return true;
            }
            if !word.contains('=') && SUDO_VALUE_LONG.contains(&name) {
                words.next();
            }
        } else if let Some(letters) = word.strip_prefix('-') {
            let mut chars = letters.chars().peekable();
            while let Some(c) = chars.next() {
                if c == 's' || c == 'i' {
                    return true;
                }
                if SUDO_VALUE_SHORT.contains(c) {
                    if chars.peek().is_none() {
                        words.next();
                    }
                    break;
                }
            }
        } else {
            return word == "su";
        }
    }
    false
}

/// Whether the words after an awk name read their program from stdin (`-f /dev/stdin`, `-f -`, `--file=-`).
fn awk_reads_stdin(after: &[&str]) -> bool {
    let stdin = |w: &str| matches!(w, "-" | "/dev/stdin");
    after.iter().enumerate().any(|(i, w)| {
        let w = dequoted(w);
        let next = after.get(i + 1).map(|n| dequoted(n));
        let joined = w
            .strip_prefix("-f")
            .or_else(|| w.strip_prefix("--file="))
            .is_some_and(|rest| stdin(rest));
        let split = matches!(w.as_str(), "-f" | "--file") && next.is_some_and(|n| stdin(&n));
        joined || split
    })
}

/// Whether a stage runs a script: any of its words is a runner, it starts with `.` or `$0`, `sudo` is asked for a shell
/// (`sudo -s`, `sudo -u root -i`, `sudo su`), or awk is told to read its program from stdin.
fn runs_a_script(stage: &str) -> bool {
    let words: Vec<&str> = stage
        .trim_start_matches('&')
        .split_ascii_whitespace()
        .map(trimmed)
        .collect();
    let first = words.first().copied().unwrap_or("");
    let command_is_dollar_zero = variable_of(first).is_some_and(|v| v == "0");
    let sudo_shell = words
        .iter()
        .enumerate()
        .any(|(i, w)| program(w) == "sudo" && sudo_asks_for_a_shell(&words[i + 1..]));
    let awk = words
        .iter()
        .enumerate()
        .any(|(i, w)| AWKS.contains(&program(w).as_str()) && awk_reads_stdin(&words[i + 1..]));
    first == "."
        || command_is_dollar_zero
        || sudo_shell
        || awk
        || words.iter().any(|w| is_runner(w))
}

/// The pipelines of `line`: split on each `;`, `&&` and `||` outside quotes, parentheses, braces and backquotes.
fn pipelines(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut depth = 0_i32;
    let mut skip = 0;
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    for (n, &(i, c)) in chars.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let next = chars.get(n + 1).map(|(_, c)| *c);
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => skip = 1,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '{' | '`') if c != '`' || depth == 0 => depth += 1,
            (None, ')' | '}' | '`') => depth = (depth - 1).max(0),
            (None, ';') if depth == 0 => {
                out.push(&line[start..i]);
                start = i + 1;
            }
            (None, '&' | '|') if depth == 0 && next == Some(c) => {
                out.push(&line[start..i]);
                start = i + 2;
                skip = 1;
            }
            _ => {}
        }
    }
    out.push(&line[start..]);
    out
}

/// The stages of a pipeline: split on each `|` that is not part of `||`.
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
    pipelines(line).into_iter().any(|pipeline| {
        let stages = stages(pipeline);
        stages
            .iter()
            .position(|s| fetches(s))
            .is_some_and(|first| stages[first + 1..].iter().any(|s| runs_a_script(s)))
    })
}

/// Whether the body of a substitution runs a fetcher as any of its commands: a word naming curl, wget or fetch (by path,
/// in any case), unless the word before it only looks it up (`command -v curl`, `which curl`).
fn substitution_fetches(body: &str) -> bool {
    let words: Vec<&str> = body
        .split(|c: char| c.is_ascii_whitespace() || "|;&(".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().enumerate().any(|(i, w)| {
        let looked_up = i > 0 && LOOKUPS.contains(&dequoted(words[i - 1]).as_str());
        FETCHERS.contains(&program(w).as_str()) && !looked_up
    })
}

/// Whether `line` hands a fetch's output to a runner (`.` and `source` included) through `$(..)`, `<(..)` or
/// backquotes.
fn substituted_into_a_runner(line: &str) -> bool {
    let substituted = [("$(", ')'), ("<(", ')'), ("`", '`')]
        .iter()
        .any(|(open, close)| {
            line.match_indices(open).any(|(i, _)| {
                let after = &line[i + open.len()..];
                substitution_fetches(after.split(*close).next().unwrap_or(""))
            })
        });
    substituted
        && (line.split_ascii_whitespace().any(is_runner)
            || pipelines(line)
                .iter()
                .any(|p| p.split_ascii_whitespace().next() == Some(".")))
}

/// The first rule (#1847): a line that says curl or wget and holds `| sh`, `| bash`, `|sh` or `|bash`.
fn first_rule(line: &str) -> bool {
    let piped = ["| sh", "| bash", "|sh", "|bash"]
        .iter()
        .any(|p| line.contains(p));
    piped && (line.contains("curl") || line.contains("wget"))
}

/// Whether `line` ends in a pipe that the shell continues on the next line (`|` and `|&`, not `||`). A line that starts
/// with a pipe is a row of a table, and a comment is no command.
fn ends_in_a_pipe(line: &str) -> bool {
    let text = line.trim();
    let piped = (text.ends_with('|') && !text.ends_with("||")) || text.ends_with("|&");
    piped && !text.starts_with(['|', '#'])
}

/// `lines` with each line that ends in a pipe joined to the next command line (blank lines and comments between them are
/// skipped), as the shell reads a pipeline that continues.
fn pipe_joined(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Option<String> = None;
    for line in lines {
        let text = match open.take() {
            Some(head) if line.trim().is_empty() || line.trim_start().starts_with('#') => {
                open = Some(head);
                continue;
            }
            Some(head) => format!("{head} {}", line.trim_start()),
            None => line,
        };
        if ends_in_a_pipe(&text) {
            open = Some(text);
        } else {
            out.push(text);
        }
    }
    out.extend(open);
    out
}

/// Whether a line fetches a script and runs it without reading it first.
///
/// The line is read as the shell reads it once its continuations are joined (`joined_lines`).
pub fn pipes_a_download_into_a_shell(line: &str) -> bool {
    first_rule(line) || piped_into_a_runner(line) || substituted_into_a_runner(line)
}

/// The commands of `text`, continuations joined as the shell joins them, that fetch a script and run it unread.
pub fn lines_piping_a_download(text: &str) -> Vec<String> {
    pipe_joined(joined_lines(text))
        .into_iter()
        .filter(|l| pipes_a_download_into_a_shell(l))
        .collect()
}

/// Each line of the checked documents, as `doc: line`, that fetches a script and runs it unread; `read` gives the text of a
/// document by its path.
pub fn documents_piping_a_download(read: &dyn Fn(&str) -> String) -> Vec<String> {
    PIPE_CHECKED_DOCS
        .iter()
        .flat_map(|doc| {
            lines_piping_a_download(&read(doc))
                .into_iter()
                .map(move |l| format!("{doc}: {l}"))
        })
        .collect()
}

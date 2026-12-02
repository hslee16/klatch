//! The pipe-into-a-shell rule (#1863): no document tells anyone to run a download without reading it first. A line is
//! refused when a stage of a pipeline after a fetch runs a shell or an interpreter (however the pipe is spaced, `|&`
//! included, behind `sudo` or `env`, by path or with a version), or when a shell is handed a fetch's output through
//! `$(..)`, `<(..)` or backquotes. A fetch is a stage that names curl, wget or a `fetch` helper, or holds a url. The first
//! rule's substring test is kept as a floor, so nothing it refused is accepted (it also refuses `| sha256sum` and
//! `|| sh`, which no document holds).

use super::fetch_lines::{dequoted, joined_lines, word_at};
use super::shell::lex;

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
    "proto/linux-keys/Dockerfile",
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
    "rscript",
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

/// The programs that run the command they are given, so `sudo env su` asks for a shell as `sudo su` does (#1911).
const SUDO_WRAPPERS: &[&str] = &[
    "env", "command", "exec", "nice", "nohup", "time", "stdbuf", "setsid",
];

/// Programs that take `curl`, `wget` or `fetch` as an argument without running it (`git fetch`, `echo curl`).
const NOT_FETCHING: &[&str] = &[
    "git", "hg", "svn", "jj", "echo", "printf", "which", "type", "whence", "grep", "rg", "man",
    "dirname", "basename",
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

/// What one word after `sudo` is.
enum SudoWord {
    /// An option that asks for a shell (`-s`, `-i`, `--shell`, `--login`).
    AsksForShell,
    /// An option that takes the next word as its value.
    TakesValue,
    /// Another option, or a wrapper or an assignment that runs what follows it: `sudo env su`, `sudo env A=b su`.
    Skipped,
    /// The command sudo runs, and whether it is `su`.
    Command { is_su: bool },
}

/// The kind of the long option `--name` or `--name=value` (`word` is the whole word).
fn long_sudo_option(long: &str, word: &str) -> SudoWord {
    let name = long.split('=').next().unwrap_or("");
    if matches!(name, "shell" | "login") {
        SudoWord::AsksForShell
    } else if !word.contains('=') && SUDO_VALUE_LONG.contains(&name) {
        SudoWord::TakesValue
    } else {
        SudoWord::Skipped
    }
}

/// The kind of the short options `-letters`: the letters are read up to the first one that takes a value, which takes
/// the next word when it ends the word.
fn short_sudo_options(letters: &str) -> SudoWord {
    let mut chars = letters.chars().peekable();
    while let Some(c) = chars.next() {
        if c == 's' || c == 'i' {
            return SudoWord::AsksForShell;
        }
        if SUDO_VALUE_SHORT.contains(c) {
            let ends_the_word = chars.peek().is_none();
            return if ends_the_word {
                SudoWord::TakesValue
            } else {
                SudoWord::Skipped
            };
        }
    }
    SudoWord::Skipped
}

fn sudo_word(word: &str) -> SudoWord {
    if let Some(long) = word.strip_prefix("--") {
        long_sudo_option(long, word)
    } else if let Some(letters) = word.strip_prefix('-') {
        short_sudo_options(letters)
    } else if SUDO_WRAPPERS.contains(&word) || word.contains('=') {
        SudoWord::Skipped
    } else {
        SudoWord::Command {
            is_su: word == "su",
        }
    }
}

/// Whether the words that follow `sudo` ask it for a shell: `-s`, `-i`, `--shell`, `--login` (alone or among other
/// options, a value-taking option skipped with its value), or `su` as the command.
fn sudo_asks_for_a_shell(after: &[&str]) -> bool {
    let mut words = after.iter().map(|w| dequoted(w));
    while let Some(word) = words.next() {
        match sudo_word(&word) {
            SudoWord::AsksForShell => return true,
            SudoWord::TakesValue => {
                words.next();
            }
            SudoWord::Skipped => {}
            SudoWord::Command { is_su } => return is_su,
        }
    }
    false
}

/// Whether the words after an awk name read their program from stdin (`-f /dev/stdin`, `-f -`, `--file=-`).
fn awk_reads_stdin(after: &[&str]) -> bool {
    let stdin = |w: &str| matches!(w, "-" | "/dev/stdin" | "/dev/fd/0");
    after.iter().enumerate().any(|(i, w)| {
        let w = dequoted(w);
        let next = after.get(i + 1).map(|n| dequoted(n));
        let joined = w
            .strip_prefix("-f")
            .or_else(|| w.strip_prefix("--file="))
            .is_some_and(&stdin);
        let split = matches!(w.as_str(), "-f" | "--file") && next.is_some_and(|n| stdin(&n));
        joined || split
    })
}

/// Whether the command of a stage (its first word) is a program that runs what it reads from stdin: `at`, `ssh`, `crontab -`,
/// `make -f -` (#1911). Only the command word counts, so `grep at` and `tee ssh.log` are not runs.
fn command_runs_stdin(words: &[&str]) -> bool {
    let Some(first) = words.first() else {
        return false;
    };
    let rest = &words[1..];
    let reads_stdin = |w: &&str| matches!(dequoted(w).as_str(), "-" | "/dev/stdin" | "/dev/fd/0");
    match program(first).as_str() {
        "at" | "ssh" => true,
        "crontab" => rest.iter().any(reads_stdin),
        "make" | "gmake" => rest.windows(2).any(|p| {
            matches!(dequoted(p[0]).as_str(), "-f" | "--file" | "--makefile") && reads_stdin(&p[1])
        }),
        _ => false,
    }
}

/// Whether the command word of a stage is built by the shell (`"$(command -v sh)"`, `${PYTHON:-python3}`,
/// `/bin/${SHELL##*/}`, a backquote): the program cannot be read from the text, so it is read as a runner (#1911).
fn command_is_an_expansion(first: &str) -> bool {
    first.contains('$') || first.contains('`')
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
    lex(stage).dot_command
        || variable_of(first).is_some_and(|v| v == "0")
        || command_runs_stdin(&words)
        || command_is_an_expansion(first)
        || program_then(&words, |name| name == "sudo", sudo_asks_for_a_shell)
        || program_then(&words, |name| AWKS.contains(&name), awk_reads_stdin)
        || words.iter().any(|w| is_runner(w))
}

/// Whether a word of `words` names a program that `is_named` accepts and the words after it satisfy `then`.
fn program_then(
    words: &[&str],
    is_named: impl Fn(&str) -> bool,
    then: fn(&[&str]) -> bool,
) -> bool {
    let named = |(i, w): (usize, &&str)| is_named(&program(w)).then(|| &words[i + 1..]);
    words.iter().enumerate().filter_map(named).any(then)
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
    lex(line).pipelines.into_iter().any(|pipeline| {
        let stages = stages(pipeline);
        stages
            .iter()
            .position(|s| fetches(s))
            .is_some_and(|first| stages[first + 1..].iter().any(|s| runs_a_script(s)))
    })
}

/// Whether the body of a substitution runs a fetcher as one of its commands: a word naming curl, wget or fetch (by path,
/// in any case) with only wrappers and options before it (`env curl`, `command -p curl`, `sudo -u root curl`). Not a
/// program that has `fetch` as an argument (`git fetch`, `echo curl`), and not a lookup (`command -v curl`, `which curl`).
fn substitution_fetches(body: &str) -> bool {
    body.split(|c: char| "|;&(){}`\n".contains(c))
        .any(|command| {
            let words: Vec<&str> = command.split_ascii_whitespace().collect();
            let Some(at) = words
                .iter()
                .position(|w| FETCHERS.contains(&program(w).as_str()))
            else {
                return false;
            };
            let flag = at > 0 && ["-v", "-V"].contains(&dequoted(words[at - 1]).as_str());
            // `-v` looks a name up only for `command` (`command -v curl`); for `env` and `time` it is verbose and runs it
            let looked_up = at > 0
                && if flag {
                    words[..at - 1].iter().any(|w| program(w) == "command")
                } else {
                    LOOKUPS.contains(&dequoted(words[at - 1]).as_str())
                };
            let argument = words[..at]
                .iter()
                .any(|w| NOT_FETCHING.contains(&program(w).as_str()));
            !looked_up && !argument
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
    substituted && (line.split_ascii_whitespace().any(is_runner) || lex(line).dot_command)
}

/// Whether `line` fetches and writes its output into a process substitution that runs a script (`curl .. > >(zsh)`).
fn fetched_into_a_process_substitution(line: &str) -> bool {
    fetches(line)
        && line.match_indices(">(").any(|(i, _)| {
            let body = line[i + 2..].split(')').next().unwrap_or("");
            body.split(['|', ';']).any(runs_a_script)
        })
}

/// The first rule (#1847): a line that says curl or wget and holds `| sh`, `| bash`, `|sh` or `|bash`.
fn first_rule(line: &str) -> bool {
    let piped = ["| sh", "| bash", "|sh", "|bash"]
        .iter()
        .any(|p| line.contains(p));
    piped && (line.contains("curl") || line.contains("wget"))
}

/// `line` up to a `#` that starts a comment: one at the start of the line or after a blank, outside quotes (#1911).
fn without_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev = ' ';
    for (i, c) in line.char_indices() {
        quote = match quote {
            Some(q) => (c != q).then_some(q),
            None if is_quote(c) => Some(c),
            None if starts_comment(prev, c) => return &line[..i],
            None => None,
        };
        prev = c;
    }
    line
}

fn is_quote(c: char) -> bool {
    c == '"' || c == '\''
}

/// Whether `c`, after the character `prev`, starts a comment: a `#` at the start of the line or after a blank.
fn starts_comment(prev: char, c: char) -> bool {
    c == '#' && prev.is_whitespace()
}

/// Whether `line` ends in a pipe that the shell continues on the next line (`|` and `|&`, not `||`). A line that starts
/// with a pipe is a row of a table, and a comment is no command.
fn ends_in_a_pipe(line: &str) -> bool {
    let text = without_comment(line).trim_end();
    let text = text.trim_start();
    let piped = (text.ends_with('|') && !text.ends_with("||")) || text.ends_with("|&");
    piped && !text.starts_with(['|', '#'])
}

/// Whether `line` fetches, pipes the fetch on and leaves a loop, `if`, `case` or group open: what follows is its body.
fn leaves_a_pipeline_open(line: &str) -> bool {
    line.contains('|') && fetches(line) && lex(line).open
}

/// `lines` with each line that ends in a pipe, or that opens a loop or group after a fetch's pipe, joined to the next command line (blank lines and comments between them are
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
        if ends_in_a_pipe(&text) || leaves_a_pipeline_open(&text) {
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
    first_rule(line)
        || piped_into_a_runner(line)
        || substituted_into_a_runner(line)
        || fetched_into_a_process_substitution(line)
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

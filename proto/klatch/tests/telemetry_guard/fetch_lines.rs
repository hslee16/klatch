//! The fetch rules of the documents and scripts (#1869): every line that runs `curl` or `wget` fetches over https from a
//! host its file lists (or from loopback, where the file shows the loopback server), through no proxy, with the
//! certificate checked, and takes no url or option from a file or an unquoted expansion. A script in `whole` scope has every
//! url judged, not only those of its fetch lines, and may name no proxy variable or client configuration file anywhere.

use super::installer::{GITHUB_HOSTS, HTTPS_ARM, Hosts, url_problems};
use super::repo;

/// The rules for one file: the hosts its urls may name, whether it may show a loopback `http` fetch, and whether every
/// url and name of it is judged (`whole`) or only its fetch lines.
pub struct Scope<'a> {
    pub path: &'a str,
    pub hosts: &'a [&'a str],
    pub loopback: bool,
    pub whole: bool,
}

/// A file of the repository and its rules.
pub struct ScopeFile {
    pub path: String,
    pub hosts: &'static [&'static str],
    pub loopback: bool,
    pub whole: bool,
}

impl ScopeFile {
    pub fn as_scope(&self) -> Scope<'_> {
        Scope {
            path: &self.path,
            hosts: self.hosts,
            loopback: self.loopback,
            whole: self.whole,
        }
    }
}

const README_HOSTS: &[&str] = &["github.com", "api.github.com", "raw.githubusercontent.com"];
const CONTRIBUTING_HOSTS: &[&str] = &["github.com", "api.github.com", "api.codescene.io"];
const VERIFY_HOSTS: &[&str] = &["crates.io", "pypi.org", "api.github.com"];

/// The named files in scope: `(path, hosts, loopback, whole)`.
const NAMED: &[(&str, &[&str], bool, bool)] = &[
    ("install/install.sh", GITHUB_HOSTS, false, true),
    ("release/verify-published.sh", VERIFY_HOSTS, false, true),
    (
        "release/linux-install-rehearsal-inner.sh",
        README_HOSTS,
        false,
        true,
    ),
    ("install/test-install.sh", &[], false, false),
    ("README.md", README_HOSTS, false, false),
    ("UNINSTALL.md", GITHUB_HOSTS, false, false),
    ("RELEASING.md", GITHUB_HOSTS, false, false),
    ("SECURITY.md", GITHUB_HOSTS, false, false),
    ("CONTRIBUTING.md", CONTRIBUTING_HOSTS, false, false),
    ("proto/klatch-server/README.md", GITHUB_HOSTS, true, false),
    (
        "release/RELEASE-NOTES.template.md",
        GITHUB_HOSTS,
        false,
        false,
    ),
    ("proto/linux-keys/Dockerfile", &[], false, false),
    ("release/homebrew/klatch.rb", GITHUB_HOSTS, false, true),
];

/// The directories whose files, subdirectories included, are in scope with no host: none of them fetches today (#1885).
const DIRS: &[&str] = &["release", "proto/scripts", ".github/workflows"];

/// Every file in scope and its rules: the named files, and each other file of `DIRS`.
pub fn fetch_scopes() -> Vec<ScopeFile> {
    fetch_scopes_in(&repo(""))
}

/// The text of the file at `rel` under `root`, or why it could not be read as text, naming the file (#1945).
pub fn read_scope_text(root: &std::path::Path, rel: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(rel))
        .map_err(|e| format!("{rel}: cannot be read as text: {e}"))
}

/// `fetch_scopes` for the repository at `root`. A dotfile of a scanned directory is not a document (a macOS Finder
/// `.DS_Store`, which git ignores and CI never sees, made the guard panic on a developer's Mac, #1945).
pub fn fetch_scopes_in(root: &std::path::Path) -> Vec<ScopeFile> {
    let mut out: Vec<ScopeFile> = NAMED
        .iter()
        .map(|(path, hosts, loopback, whole)| ScopeFile {
            path: path.to_string(),
            hosts,
            loopback: *loopback,
            whole: *whole,
        })
        .collect();
    for dir in DIRS {
        let mut files = Vec::new();
        files_under(root, dir, &mut files);
        files.retain(|p| !out.iter().any(|s| s.path == *p));
        files.sort();
        out.extend(files.into_iter().map(|path| ScopeFile {
            path,
            hosts: &[],
            loopback: false,
            whole: false,
        }));
    }
    out
}

/// Every file under `dir` of `root`, subdirectories included, as `dir/sub/name`. A dotfile or dot directory is not a
/// document (#1945), and neither is Python's `__pycache__` (bytecode git ignores).
fn files_under(root: &std::path::Path, dir: &str, out: &mut Vec<String>) {
    for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "__pycache__" {
            continue;
        }
        let rel = format!("{dir}/{name}");
        if e.path().is_dir() {
            files_under(root, &rel, out);
        } else if e.path().is_file() {
            out.push(rel);
        }
    }
}

/// The curl options that send the connection somewhere else, turn off the certificate check, or read options or urls from
/// a file (a long option is matched by its start, so `--socks5-hostname` and `--proxy-insecure` are found).
const CURL_LONG: &[&str] = &[
    "--proxy",
    "--preproxy",
    "--socks",
    "--connect-to",
    "--resolve",
    "--insecure",
    "--config",
    "--doh-",
    "--dns-",
    "--cacert",
    "--capath",
    "--unix-socket",
    "--abstract-unix-socket",
    "--haproxy",
    "--alt-svc",
    "--variable",
    "--expand-",
];
const CURL_SHORT: &str = "xkK";

/// The same for wget, whose long options may be shortened to any unambiguous start (`--input` is `--input-file`).
const WGET_LONG: &[&str] = &[
    "--input-file",
    "--input-metalink",
    "--execute",
    "--no-check-certificate",
    "--config",
    "--base",
    "--ca-certificate",
    "--ca-directory",
    "--use-askpass",
    "--dns-servers",
    "--bind-dns-address",
];
const WGET_SHORT: &str = "ieB";

/// The names of the variables and files that point curl or wget at a proxy, a configuration or other certificates.
const CLIENT_NAMES: &[&str] = &[
    "curl_home",
    "wgetrc",
    "system_wgetrc",
    "curl_ca_bundle",
    "ssl_cert_file",
    "ssl_cert_dir",
];

/// `text` without the characters the shell removes as quoting: an evasion like `c""url` reads as `curl`.
pub fn dequoted(text: &str) -> String {
    text.chars().filter(|c| !"\"'\\".contains(*c)).collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The byte offsets where `word` is written in `text` as a whole word (no letter, digit, `_` or `-` on either side).
pub fn word_at(text: &str, word: &str) -> Vec<usize> {
    let bound = |c: Option<char>| c.is_none_or(|c| !is_ident(c) && c != '-');
    text.match_indices(word)
        .filter(|(i, _)| {
            bound(text[..*i].chars().next_back()) && bound(text[i + word.len()..].chars().next())
        })
        .map(|(i, _)| i)
        .collect()
}

/// Whether `text`, its quoting removed and in any case (a case-insensitive disk runs `CURL`), runs or names curl or wget.
pub fn names_a_client(text: &str) -> bool {
    let plain = dequoted(text).to_ascii_lowercase();
    ["curl", "wget"]
        .iter()
        .any(|w| !word_at(&plain, w).is_empty())
}

/// The lines of `text` with each line ending in a backslash joined to the next, as the shell reads them.
pub fn joined_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        match line.strip_suffix('\\') {
            Some(head) => current.push_str(head),
            None => {
                current.push_str(line);
                out.push(std::mem::take(&mut current));
            }
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The proxy variables (any name ending in `_proxy`, in any case), client configuration files and certificate variables
/// that `text` names.
pub fn client_config_names(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut out: Vec<String> = lower
        .split(|c: char| !is_ident(c))
        .filter(|w| w.ends_with("_proxy") || CLIENT_NAMES.contains(w))
        .map(str::to_string)
        .collect();
    out.extend(
        ["curlrc", "wgetrc"]
            .iter()
            .filter(|n| lower.contains(*n))
            .map(|n| n.to_string()),
    );
    out
}

/// Each character of `text` and whether it stands outside quotes (a quote that opens or closes a string does not).
fn with_quoting(text: &str) -> Vec<(char, bool)> {
    let mut quote: Option<char> = None;
    text.chars()
        .map(|c| {
            let is_quote = c == '"' || c == '\'';
            let free = quote.is_none() && !is_quote;
            quote = match quote {
                None if is_quote => Some(c),
                Some(q) if q == c => None,
                q => q,
            };
            (c, free)
        })
        .collect()
}

/// `text` split at each character outside quotes that `sep` accepts (the separator dropped, quotes kept).
fn split_unquoted(text: &str, sep: impl Fn(char) -> bool) -> Vec<String> {
    let mut out = vec![String::new()];
    for (c, free) in with_quoting(text) {
        if free && sep(c) {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out
}

/// The words of a command segment, split on unquoted blanks, as written (quotes kept).
fn words(segment: &str) -> Vec<String> {
    let mut out = split_unquoted(segment, |c| c.is_ascii_whitespace());
    out.retain(|w| !w.is_empty());
    out
}

/// The command segments of a line: split on the unquoted characters that end a simple command or open a nested one.
fn segments(line: &str) -> Vec<String> {
    split_unquoted(line, |c| "|;&(){}`".contains(c))
}

/// Whether a word has a `$` outside quotes (the shell splits what it expands into more words, so options may appear), or
/// is `$@` or `$*` anywhere.
fn unquoted_expansion(word: &str) -> bool {
    let free_dollar = with_quoting(word)
        .into_iter()
        .any(|(c, free)| free && c == '$');
    free_dollar || word.contains("$@") || word.contains("$*")
}

/// Whether the option `word` of the client `tool` is one of its refused options.
fn refused_option(tool: &str, word: &str) -> bool {
    let (long, short, prefix_of_long) = match tool {
        "curl" => (CURL_LONG, CURL_SHORT, false),
        _ => (WGET_LONG, WGET_SHORT, true),
    };
    if let Some(rest) = word.strip_prefix("--") {
        let name = format!("--{}", rest.split('=').next().unwrap_or(""));
        let shortened =
            prefix_of_long && name.len() > 2 && long.iter().any(|l| l.starts_with(&name));
        return shortened || long.iter().any(|l| name.starts_with(l));
    }
    word.strip_prefix('-')
        .is_some_and(|letters| letters.chars().any(|c| short.contains(c)))
}

/// What is wrong with the words that follow the client `tool` in one command segment.
fn client_word_problems(tool: &str, rest: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for word in rest {
        if unquoted_expansion(word) {
            out.push(format!(
                "{tool} is given an expansion that may add any option: {word}"
            ));
        } else if refused_option(tool, &dequoted(word)) {
            out.push(format!(
                "{tool} is given a proxy, redirect, certificate or file option: {word}"
            ));
        }
    }
    out
}

/// The program a word names: its directory removed, in lower case.
fn base(word: &str) -> String {
    word.rsplit('/').next().unwrap_or("").to_ascii_lowercase()
}

/// What is wrong with the options of the curl and wget runs of one line: a refused option, an unquoted expansion, or
/// `xargs` handing it urls from its input.
pub fn option_problems(line: &str) -> Vec<String> {
    let mut out: Vec<String> = segments(line)
        .iter()
        .flat_map(|segment| segment_problems(segment))
        .collect();
    out.extend(quoted_run_problems(line));
    out.sort();
    out.dedup();
    out
}

/// What is wrong with the client run of one command segment, if it has one.
fn segment_problems(segment: &str) -> Vec<String> {
    let words = words(segment);
    let plain: Vec<String> = words.iter().map(|w| dequoted(w)).collect();
    let Some(at) = plain
        .iter()
        .position(|w| base(w) == "curl" || base(w) == "wget")
    else {
        return Vec::new();
    };
    let tool = base(&plain[at]);
    let mut out = Vec::new();
    if plain[..at].iter().any(|w| base(w) == "xargs") {
        out.push(format!(
            "xargs hands {} urls from its input: {segment}",
            plain[at]
        ));
    }
    out.extend(client_word_problems(&tool, &words[at + 1..]));
    out.extend(schemeless_problems(&tool, &words[at + 1..]));
    out
}

/// What is wrong with a client run inside a quoted word, judged as its own line: the argument of `sh -c`, `env -S` or
/// `eval`, and any `$(..)` or backtick substitution (a quoted pattern such as `grep -F "curl $flags"` runs nothing).
fn quoted_run_problems(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for segment in segments(line) {
        let ws = words(&segment);
        for (i, word) in ws.iter().enumerate() {
            let runs = i > 0 && matches!(dequoted(&ws[i - 1]).as_str(), "-c" | "-S" | "eval");
            for body in quoted_bodies(word) {
                out.extend(body_problems(&body, runs));
            }
        }
    }
    out
}

/// What is wrong with the client runs in the body of a quoted word: the body itself when `runs` (it is a script), and
/// each substitution in it.
fn body_problems(body: &str, runs: bool) -> Vec<String> {
    let mut out = Vec::new();
    if runs && names_a_client(body) {
        out.extend(option_problems(body));
    }
    for inner in substitutions(body).iter().filter(|s| names_a_client(s)) {
        out.extend(option_problems(inner));
    }
    out
}

/// The commands inside the `$(..)` and backtick substitutions of `text`.
fn substitutions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut k = 0;
    while k < chars.len() {
        if chars[k] == '$' && chars.get(k + 1) == Some(&'(') {
            let end = closing_paren(&chars, k + 1);
            out.push(chars[k + 2..end.max(k + 2)].iter().collect());
        } else if chars[k] == '`'
            && let Some(len) = chars[k + 1..].iter().position(|c| *c == '`')
        {
            out.push(chars[k + 1..k + 1 + len].iter().collect());
            k += len + 1;
        }
        k += 1;
    }
    out
}

/// The index of the `)` that closes the `(` at `open`, or the end of `chars` when it never closes.
fn closing_paren(chars: &[char], open: usize) -> usize {
    let mut depth = 0;
    for (j, c) in chars.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    chars.len()
}

/// The text inside each quoted part of one word, outer quotes removed (`x="$(curl a)"` gives `$(curl a)`).
fn quoted_bodies(word: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut quote: Option<char> = None;
    let mut body = String::new();
    for c in word.chars() {
        match quote {
            None if c == '"' || c == '\'' => quote = Some(c),
            Some(q) if c == q => {
                out.push(std::mem::take(&mut body));
                quote = None;
            }
            Some(_) => body.push(c),
            None => {}
        }
    }
    out
}

/// The options whose next word is a value (an output name), not a url.
const VALUE_OPTIONS: &[&str] = &[
    "-o",
    "-O",
    "-P",
    "--output",
    "--output-document",
    "--directory-prefix",
];

/// Whether `label` is one dot-separated part of a host name.
fn is_host_label(label: &str) -> bool {
    !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Whether `host` is a dotted name whose last part is at least two characters (`evil.example`).
fn is_dotted_host(host: &str) -> bool {
    host.contains('.')
        && host.split('.').all(is_host_label)
        && host.rsplit('.').next().is_some_and(|tld| tld.len() >= 2)
}

/// Whether `rest` (what follows the host) starts with a port: `:8080` and `:8080/x`.
fn starts_with_a_port(rest: &str) -> bool {
    rest.strip_prefix(':').is_some_and(|r| {
        r.split('/')
            .next()
            .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    })
}

/// Whether a word is a host written with no scheme, which curl reads as `http://` and wget as `http://` too: a dotted
/// name followed by a path, or a name with a port (`evil.example/x`, `evil.example:8080`).
fn is_schemeless_url(word: &str) -> bool {
    let word = word.trim_matches(|c| c == '"' || c == '\'');
    if word.contains("://") || word.starts_with(['-', '$', '/', '.', '~']) {
        return false;
    }
    let host_end = word.find(['/', ':']).unwrap_or(word.len());
    let (host, rest) = word.split_at(host_end);
    is_dotted_host(host) && (rest.starts_with('/') || starts_with_a_port(rest))
}

/// The scheme-less urls among the words after the client `tool`, skipping the value of an output option.
fn schemeless_problems(tool: &str, rest: &[String]) -> Vec<String> {
    let plain: Vec<String> = rest.iter().map(|w| dequoted(w)).collect();
    plain
        .iter()
        .enumerate()
        .filter(|(i, w)| {
            let value = *i > 0 && VALUE_OPTIONS.contains(&plain[*i - 1].as_str());
            !value && is_schemeless_url(w)
        })
        .map(|(_, w)| format!("{tool} is given a url with no scheme (read as http): {w}"))
        .collect()
}

fn hosts_of<'a>(scope: &'a Scope<'a>) -> Hosts<'a> {
    Hosts {
        names: scope.hosts,
        loopback: scope.loopback,
        label: scope.path,
    }
}

/// What is wrong with one fetch line by the rules of `scope`: its urls, its options and the client names it holds.
pub fn fetch_line_problems(line: &str, scope: &Scope<'_>) -> Vec<String> {
    let mut out = url_problems(line, &hosts_of(scope));
    out.extend(option_problems(line));
    out.extend(
        client_config_names(line)
            .into_iter()
            .map(|n| format!("{}: names a proxy or client configuration: {n}", scope.path)),
    );
    out
}

/// What is wrong with a document or script by the rules of `scope`: each fetch line, and in `whole` scope every url and
/// client name of the text.
pub fn document_problems(text: &str, scope: &Scope<'_>) -> Vec<String> {
    let mut out: Vec<String> = joined_lines(text)
        .iter()
        .filter(|line| names_a_client(line))
        .flat_map(|line| fetch_line_problems(line, scope))
        .collect();
    if scope.whole {
        // the installer's one scheme pattern is not a url (see `HTTPS_ARM`)
        let scanned = if scope.path.ends_with("install.sh") {
            text.replacen(HTTPS_ARM, "", 1)
        } else {
            text.to_string()
        };
        out.extend(url_problems(&scanned, &hosts_of(scope)));
        let names = client_config_names(text).into_iter();
        out.extend(
            names.map(|n| format!("{}: names a proxy or client configuration: {n}", scope.path)),
        );
    }
    out.sort();
    out.dedup();
    out
}

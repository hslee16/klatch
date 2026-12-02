//! The url rules (#1847, #1869): every url a script writes is `https://` to a listed host, judged exactly. A url is found
//! wherever `://` is written, in any case: inside a `${VAR:-default}`, in quotes, in a comment, mid-word. Its scheme is the
//! run of letters and digits before `://` (from its first letter), as the shell hands it on: the `-` of `${VAR-https://..}`
//! is the shell's, not the scheme's. Something the shell joins onto the front of a url (a variable, a command, a quoted
//! word) makes it refused, since the host judged is then not where the url goes. A scheme curl or wget speaks written
//! without its two slashes, or with a colon or slashes from a variable, is refused too. The installer's own rules (its
//! fetch calls and `BASE`, #1864) are in `installer_calls`.

pub use super::installer_calls::installer_problems;

/// The hosts the installer may fetch from, compared with the whole authority of a url: no port, no user, no other label.
pub const GITHUB_HOSTS: &[&str] = &["github.com", "api.github.com"];

/// The loopback hosts a document may show an `http` fetch to, with a port.
const LOOPBACK: &[&str] = &["127.0.0.1", "localhost", "[::1]"];

/// The schemes curl and wget speak: written with a colon but without the two slashes (`https:evil.example`), a client may
/// still read one as a url, so the check refuses it.
pub const SCHEMES: &[&str] = &[
    "http", "https", "ftp", "ftps", "sftp", "scp", "file", "ws", "wss", "tftp", "telnet", "dict",
    "gopher", "gophers", "ldap", "ldaps", "smb", "smbs", "rtsp", "mqtt", "mqtts", "imap", "imaps",
    "pop3", "pop3s", "smtp", "smtps",
];

/// What the shell drops from the end of a word that holds a url: a closing quote, a closing brace of `${...}`, a closing
/// parenthesis of `$(...)`, a closing bracket and a command separator.
const CLOSERS: &[char] = &['"', '\'', '}', ')', ']', ';'];

/// Where the urls of a text may go: the hosts compared exactly, whether an `http` or `https` url to a loopback address
/// is allowed, and the name the problems give the file.
pub struct Hosts<'a> {
    pub names: &'a [&'a str],
    pub loopback: bool,
    pub label: &'a str,
}

const INSTALLER: Hosts<'static> = Hosts {
    names: GITHUB_HOSTS,
    loopback: false,
    label: "install.sh",
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The start of the scheme that ends at byte `end` of `text`: the run of ASCII letters and digits before it, from its
/// first letter (a scheme starts with a letter).
fn scheme_start(text: &str, end: usize) -> usize {
    let run = text[..end]
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_alphanumeric())
        .last()
        .map_or(end, |(i, _)| i);
    text[run..end]
        .find(|c: char| c.is_ascii_alphabetic())
        .map_or(end, |i| run + i)
}

/// Whether `name` is a shell variable name, or a positional parameter.
fn is_name(name: &str) -> bool {
    let positional = !name.is_empty() && name.chars().all(|c| c.is_ascii_digit());
    let named = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(is_ident);
    positional || named
}

/// Whether `before` ends with the operator of a `${NAME-word}` the url is the word of: `-`, `+`, `=` or `?`, with or
/// without a colon.
fn ends_in_default_operator(before: &str) -> bool {
    let Some(rest) = before.strip_suffix(['-', '+', '=', '?']) else {
        return false;
    };
    let rest = rest.strip_suffix(':').unwrap_or(rest);
    let head = rest.trim_end_matches(is_ident);
    head.ends_with("${") && is_name(&rest[head.len()..])
}

/// Whether `before` ends with `NAME` or `--option` that starts a word: the `=` after it makes an assignment or an option
/// whose value is the url.
fn ends_in_assignment_or_option(before: &str) -> bool {
    let head = before.trim_end_matches(|c: char| is_ident(c) || c == '-');
    let word = &before[head.len()..];
    let starts_word = head
        .chars()
        .next_back()
        .is_none_or(|c| c.is_ascii_whitespace() || ";(&|".contains(c));
    let shaped = match word.strip_prefix("--") {
        Some(option) => !option.is_empty() && !option.starts_with('-'),
        None => is_name(word) && !word.starts_with(|c: char| c.is_ascii_digit()),
    };
    starts_word && shaped
}

/// Whether the shell joins something onto the front of the url whose scheme starts at byte `start`: the word that holds
/// it must start there (after its opening quotes), or the url must be the value of an assignment, an option or a
/// `${NAME-word}` default.
fn joined_before(text: &str, start: usize) -> bool {
    let before = text[..start].trim_end_matches(['"', '\'']);
    match before.chars().next_back() {
        None => false,
        Some(c) if c.is_ascii_whitespace() || "(|;&<>".contains(c) => false,
        Some(_) if ends_in_default_operator(before) => false,
        Some('=') => !ends_in_assignment_or_option(&before[..before.len() - 1]),
        Some(_) => true,
    }
}

/// The authority of the url whose `://` ends at byte `from`: the text up to the first `/` or ASCII blank (the shell
/// splits on no other; a `?` or `#` straight after the host stays in it, so `https://github.com?x` is refused), without
/// the closers the shell drops from the end of the word. A quote or brace inside it stays, so a host the shell joins after
/// a closing quote (`"https://github.com"evil.example`) is not GitHub's.
fn authority_at(text: &str, from: usize) -> &str {
    let rest = &text[from..];
    let end = rest
        .find(|c: char| c == '/' || c.is_ascii_whitespace())
        .unwrap_or(rest.len());
    let run = &rest[..end];
    if rest[end..].starts_with('/') {
        run
    } else {
        run.trim_end_matches(CLOSERS)
    }
}

/// One url of a text: its scheme as the shell hands it on (empty when no letter comes before `://`), its authority, and
/// whether something is joined onto its front.
pub struct FoundUrl<'a> {
    pub scheme: &'a str,
    pub authority: &'a str,
    pub joined: bool,
}

/// Every url of `text`: each place `://` is written.
pub fn urls_in(text: &str) -> Vec<FoundUrl<'_>> {
    text.match_indices("://")
        .map(|(i, _)| {
            let start = scheme_start(text, i);
            FoundUrl {
                scheme: &text[start..i],
                authority: authority_at(text, i + 3),
                joined: start < i && joined_before(text, start),
            }
        })
        .collect()
}

/// Whether the authority is a loopback host, with a port or without.
fn is_loopback(authority: &str) -> bool {
    LOOPBACK.iter().any(|host| {
        authority.strip_prefix(host).is_some_and(|port| {
            port.is_empty()
                || port
                    .strip_prefix(':')
                    .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        })
    })
}

/// Whether what follows a scheme word comes from somewhere the check cannot read: an expansion or a backslash straight
/// after it, or quotes and then an expansion, a colon or a slash.
fn spliced_after(after: &str) -> bool {
    let unquoted = after.trim_start_matches(['"', '\'']);
    let quoted = unquoted.len() < after.len() && unquoted.starts_with(['$', '`', ':', '/']);
    after.starts_with(['$', '`', '\\']) || quoted
}

/// Each word of letters and digits of `text` that starts after a character that is not a letter, digit or `_`, with the
/// text after it.
fn alnum_words(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.char_indices().filter_map(|(i, c)| {
        let starts_word = text[..i].chars().next_back().is_none_or(|p| !is_ident(p));
        let len = text[i..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(text.len() - i);
        (c.is_ascii_alphabetic() && starts_word).then(|| (&text[i..i + len], &text[i + len..]))
    })
}

/// The SCHEMES words of `text` (in any case) whose colon or slashes come from somewhere the check cannot read
/// (`https${C}//evil.example`, `"https":"//evil.example"`).
pub fn spliced_schemes(text: &str) -> Vec<String> {
    alnum_words(text)
        .map(|(word, after)| (word.to_ascii_lowercase(), after))
        .filter(|(word, after)| SCHEMES.contains(&word.as_str()) && spliced_after(after))
        .map(|(word, _)| word)
        .collect()
}

/// The schemes of `SCHEMES` that `text` writes with a colon and without the two slashes. A shell variable followed by a
/// colon (`$FILE:x`, `${FILE:-x}`) is not one.
pub fn slashless_urls(text: &str) -> Vec<String> {
    text.match_indices(':')
        .filter(|(i, _)| !text[i + 1..].starts_with("//"))
        .filter_map(|(i, _)| {
            let start = scheme_start(text, i);
            let word = text[start..i].to_ascii_lowercase();
            let variable = text[..start].ends_with('$') || text[..start].ends_with("${");
            (SCHEMES.contains(&word.as_str()) && !variable).then_some(word)
        })
        .collect()
}

/// Whether `hosts` allows the url as a fetch from loopback: `http` or `https` to a loopback host, where the file may show one.
fn allowed_loopback(url: &FoundUrl<'_>, hosts: &Hosts<'_>) -> bool {
    let web = url.scheme == "http" || url.scheme == "https";
    hosts.loopback && web && is_loopback(url.authority)
}

/// What is wrong with one url, by `hosts`.
fn url_problem(url: &FoundUrl<'_>, hosts: &Hosts<'_>) -> Vec<String> {
    let loopback = allowed_loopback(url, hosts);
    let checks = [
        (
            url.scheme != "https" && !loopback,
            "uses a url that is not https",
        ),
        (
            !hosts.names.contains(&url.authority) && !loopback,
            "mentions another host",
        ),
        (url.joined, "joins something onto the front of a url"),
    ];
    // a password written before the `@` of the authority is never repeated in a message
    let shown = match url.authority.rsplit_once('@') {
        Some((_, host)) => format!("***@{host}"),
        None => url.authority.to_string(),
    };
    checks
        .iter()
        .filter(|(bad, _)| *bad)
        .map(|(_, what)| format!("{} {what}: {}://{shown}", hosts.label, url.scheme))
        .collect()
}

/// What is wrong with the urls of `text`, by `hosts`: a scheme that is not `https` exactly, a host that is not listed
/// exactly, something joined onto the front of a url, a scheme written without its two slashes, or a colon or slashes
/// from somewhere the check cannot read.
pub fn url_problems(text: &str, hosts: &Hosts<'_>) -> Vec<String> {
    let label = hosts.label;
    let mut out: Vec<String> = urls_in(text)
        .iter()
        .flat_map(|u| url_problem(u, hosts))
        .collect();
    out.extend(
        slashless_urls(text)
            .into_iter()
            .map(|s| format!("{label} writes a {s}: url without its two slashes")),
    );
    out.extend(
        spliced_schemes(text)
            .into_iter()
            .map(|s| format!("{label} builds a {s} url from parts the check cannot read")),
    );
    out
}

/// The case arm of the installer's base check that lets an https base through. It is a pattern that looks like the start
/// of a url, so the url scan leaves its first occurrence out; `installer_calls::PRELUDE` pins the arm in place.
pub const HTTPS_ARM: &str = "https://[!/?#]*) ;;";

/// What is wrong with the urls of an installer script: `url_problems` with GitHub's two hosts.
pub fn installer_url_problems(script: &str) -> Vec<String> {
    url_problems(&script.replacen(HTTPS_ARM, "", 1), &INSTALLER)
}

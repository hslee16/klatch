//! The installer check (#1847): every url `install.sh` writes is `https://` to GitHub, its host judged exactly. A url is
//! found wherever `://` is written, in any case: inside a `${VAR:-default}`, in quotes, in a comment, mid-word. A scheme
//! curl or wget speaks written without its two slashes is refused too.

/// The hosts the installer may fetch from, compared with the whole authority of a url: no port, no user, no other label.
const GITHUB_HOSTS: &[&str] = &["github.com", "api.github.com"];

/// The schemes curl and wget speak: written with a colon but without the two slashes (`https:evil.example`), a client may
/// still read one as a url, so the check refuses it.
const SCHEMES: &[&str] = &[
    "http", "https", "ftp", "ftps", "sftp", "scp", "file", "ws", "wss", "tftp", "telnet", "dict",
    "gopher", "gophers", "ldap", "ldaps", "smb", "smbs", "rtsp", "mqtt", "mqtts", "imap", "imaps",
    "pop3", "pop3s", "smtp", "smtps",
];

/// What the shell drops from the end of a word that holds a url: a closing quote, a closing brace of `${...}`, a closing
/// parenthesis of `$(...)`, a closing bracket and a command separator.
const CLOSERS: &[char] = &['"', '\'', '}', ')', ']', ';'];

fn is_scheme_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+.-".contains(c)
}

/// The start of the scheme that ends at byte `end` of `text`: the run of scheme characters before it, from its first
/// letter (a scheme starts with a letter, so the `-` of `${VAR:-https://...}` is not part of it).
fn scheme_start(text: &str, end: usize) -> usize {
    let run = text[..end]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_scheme_char(*c))
        .last()
        .map_or(end, |(i, _)| i);
    text[run..end]
        .find(|c: char| c.is_ascii_alphabetic())
        .map_or(end, |i| run + i)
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

/// One url of a script: its scheme as written (empty when no scheme character comes before `://`) and its authority.
pub struct FoundUrl<'a> {
    pub scheme: &'a str,
    pub authority: &'a str,
}

/// Every url of `script`: each place `://` is written.
pub fn urls_in(script: &str) -> Vec<FoundUrl<'_>> {
    script
        .match_indices("://")
        .map(|(i, _)| FoundUrl {
            scheme: &script[scheme_start(script, i)..i],
            authority: authority_at(script, i + 3),
        })
        .collect()
}

/// The schemes of `SCHEMES` that `script` writes with a colon and without the two slashes. A shell variable followed by a
/// colon (`$FILE:x`, `${FILE:-x}`) is not one.
pub fn slashless_urls(script: &str) -> Vec<String> {
    script
        .match_indices(':')
        .filter(|(i, _)| !script[i + 1..].starts_with("//"))
        .filter_map(|(i, _)| {
            let start = scheme_start(script, i);
            let word = script[start..i].to_ascii_lowercase();
            let variable = script[..start].ends_with('$') || script[..start].ends_with("${");
            (SCHEMES.contains(&word.as_str()) && !variable).then_some(word)
        })
        .collect()
}

/// What is wrong with the urls of an installer script: a scheme that is not `https` exactly, a host that is not GitHub's
/// exactly, or a scheme written without its two slashes.
pub fn installer_url_problems(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    for url in urls_in(script) {
        let (scheme, host) = (url.scheme, url.authority);
        if scheme != "https" {
            out.push(format!(
                "install.sh uses a url that is not https: {scheme}://{host}"
            ));
        }
        if !GITHUB_HOSTS.contains(&host) {
            out.push(format!(
                "install.sh mentions another host: {scheme}://{host}"
            ));
        }
    }
    out.extend(
        slashless_urls(script)
            .into_iter()
            .map(|s| format!("install.sh writes a {s}: url without its two slashes")),
    );
    out
}

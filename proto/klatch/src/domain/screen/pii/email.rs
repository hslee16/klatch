//! A personal email address: a local part with a letter or digit, a domain with an alphabetic top level, and not a
//! role mailbox, a GitHub no-reply address or an address in commit metadata.

const ROLE_MAILBOXES: &[&str] = &[
    "support",
    "info",
    "noreply",
    "no-reply",
    "security",
    "press",
    "hello",
    "admin",
    "contact",
    "sales",
    "help",
    "abuse",
    "privacy",
    "legal",
    "git",
    "postmaster",
    "webmaster",
    "team",
    "docs",
];

const GIT_TRAILERS: &[&str] = &[
    "signed-off-by",
    "author:",
    "co-authored-by",
    "committer:",
    "reviewed-by",
    "acked-by",
    "tested-by",
    "reported-by",
];

fn is_local(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_domain(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

pub(super) fn email(b: &[u8]) -> bool {
    b.iter()
        .enumerate()
        .filter(|(_, c)| **c == b'@')
        .any(|(at, _)| address_at(b, at))
}

/// Whether the `@` at `at` joins a personal local part to a domain.
fn address_at(b: &[u8], at: usize) -> bool {
    let s = at - b[..at].iter().rev().take_while(|c| is_local(**c)).count();
    let local = &b[s..at];
    if !local.iter().any(u8::is_ascii_alphanumeric) {
        return false;
    }
    let e = at + 1 + b[at + 1..].iter().take_while(|c| is_domain(**c)).count();
    let domain = &b[at + 1..e];
    let domain = domain.strip_suffix(b".").unwrap_or(domain);
    has_tld(domain) && !role(b, local, domain, s)
}

/// A dot that is not the first byte, then a top level of two or more letters.
fn has_tld(domain: &[u8]) -> bool {
    domain
        .iter()
        .rposition(|c| *c == b'.')
        .is_some_and(|dot| dot > 0 && tld_ok(&domain[dot + 1..]))
}

fn tld_ok(tld: &[u8]) -> bool {
    tld.len() >= 2 && tld.iter().all(u8::is_ascii_alphabetic)
}

/// A shared mailbox, a GitHub no-reply address, or an address in commit metadata. `git@host:path` is a clone address,
/// not a person.
fn role(b: &[u8], local: &[u8], domain: &[u8], s: usize) -> bool {
    std::str::from_utf8(local).is_ok_and(|l| ROLE_MAILBOXES.contains(&l))
        || domain.ends_with(b"noreply.github.com")
        || git_metadata_before(b, s)
}

/// Whether the address at `at` follows a commit trailer or an `Author:` line, which is metadata, not a person's contact.
fn git_metadata_before(b: &[u8], at: usize) -> bool {
    let from = at.saturating_sub(80);
    let before = String::from_utf8_lossy(&b[from..at]);
    // only the stretch after the last line break or `>` that closes an earlier address counts
    let tail = before.rsplit(['\n', '>']).next().unwrap_or("");
    GIT_TRAILERS.iter().any(|t| tail.contains(t))
}

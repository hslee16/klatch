//! A connection URL whose password is a reference (`${DB_PASSWORD:-}`, `$DB_PASSWORD!`, `$config['password']`)
//! carries no secret, but the label rules read the label word inside it and the host after it as a labelled value
//! (#2514). Such a reference is taken out of the text those rules see.
//!
//! Only a whole, closed reference with no text of its own is taken out: an expansion with a default or a message,
//! anything left over before the `@`, a second `@` or something that is not a host after it leaves the text as it
//! was. The URL rule still judges the password as written.
//!
//! The work grows in step with the text (#2350): everything read after one `://` stops before the next one can
//! start, and the search for a second `@` stops at the `@` of the next URL that could repeat it.

use std::borrow::Cow;

use super::credentials::examined;

/// What is left where a reference was: a placeholder to the label rules, and no `{{` or `}}` that could pair with a
/// template around it.
const TAKEN: &str = "<>";

/// Most punctuation marks after `$NAME` that are not part of a value, as for a placeholder.
const MARKS: usize = 3;

/// How many bytes at the front of `text` pass `keep` (ASCII only).
fn run(text: &str, keep: impl Fn(u8) -> bool) -> usize {
    let len = text.bytes().take_while(|b| keep(*b)).count();
    examined(len);
    len
}

/// The length of `${NAME}`, `${NAME:-}` and the like at the front of `text`: nothing between the operator and `}`.
fn braced(text: &str) -> Option<usize> {
    let rest = text.strip_prefix("${")?;
    let name = run(rest, |b| b.is_ascii_alphanumeric() || b == b'_');
    let after = &rest[name..];
    let after = after.strip_prefix(':').unwrap_or(after);
    let after = after.strip_prefix(['-', '=', '?', '+']).unwrap_or(after);
    let after = after.strip_prefix('}')?;
    (name > 0).then(|| text.len() - after.len())
}

/// The length of a `${...}` at the front of `text`, with whatever it holds, nested braces included. A space or a `/`
/// ends the search, so the work stays in step with the text.
fn closed_braces(text: &str) -> Option<usize> {
    if !text.starts_with("${") {
        return None;
    }
    let mut depth = 0usize;
    let mut read = 0;
    let end = text.bytes().enumerate().skip(1).find_map(|(i, b)| {
        read = i;
        match b {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ if b == b'/' || b.is_ascii_whitespace() => return Some(None),
            _ => {}
        }
        (depth == 0).then_some(Some(i + 1))
    });
    examined(read);
    end.flatten()
}

/// The literal text of a password that begins with a braced reference, with every closed `${...}` taken out, and
/// those references (#3298). `None` when `password` does not begin with a closed one.
pub(super) fn beside_references(password: &str) -> Option<(String, Vec<&str>)> {
    closed_braces(password)?;
    let (mut literal, mut references, mut rest) = (String::new(), Vec::new(), password);
    while let Some(at) = rest.find("${") {
        let Some(len) = closed_braces(&rest[at..]) else {
            break;
        };
        literal.push_str(&rest[..at]);
        references.push(&rest[at..at + len]);
        rest = &rest[at + len..];
    }
    literal.push_str(rest);
    Some((literal, references))
}

/// How many bytes of `text` are the user of a URL: plain characters, `$NAME` and `${...}` (#3298).
pub(super) fn user_len(text: &str) -> usize {
    let mut at = 0;
    loop {
        at += run(&text[at..], |b| {
            b.is_ascii_alphanumeric() || b"._~%+-".contains(&b)
        });
        let rest = &text[at..];
        if let Some(len) = closed_braces(rest) {
            at += len;
        } else if let Some(name) = rest.strip_prefix('$') {
            match run(name, |b| b.is_ascii_alphanumeric() || b == b'_') {
                0 => return at,
                len => at += 1 + len,
            }
        } else {
            return at;
        }
    }
}

/// The length of one subscript, `['key']`, `["key"]` or `[key]`, at the front of `text`.
fn subscript(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('[')?;
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'));
    let rest = &rest[quote.map_or(0, char::len_utf8)..];
    let key = run(rest, |b| b.is_ascii_alphanumeric() || b == b'_');
    let mut after = &rest[key..];
    if let Some(quote) = quote {
        after = after.strip_prefix(quote)?;
    }
    let after = after.strip_prefix(']')?;
    (key > 0).then(|| text.len() - after.len())
}

/// The length of `$name['key']`, or of `$NAME` and up to `MARKS` marks, at the front of `text`. Marks are allowed
/// only after an upper case name: `$some_Pass!` may be a password someone made up (#2351).
fn dollar(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('$')?;
    let name = run(rest, |b| b.is_ascii_alphanumeric() || b == b'_');
    if name == 0 {
        return None;
    }
    let mut end = 1 + name;
    if text[end..].starts_with('[') {
        while let Some(len) = subscript(&text[end..]) {
            end += len;
        }
        return Some(end);
    }
    if rest[..name].bytes().any(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let marks = text[end..]
        .bytes()
        .take(MARKS)
        .take_while(|b| b"!?*#%=".contains(b))
        .count();
    // Without a mark no label rule matches inside the name, so there is nothing to take out.
    (marks > 0).then_some(end + marks)
}

/// Whether `text`, just after the `@`, is a host (with an optional port) and the word holds no second `@`.
fn host_follows(text: &str) -> bool {
    let host = run(text, |b| {
        b.is_ascii_alphanumeric() || b".-_:$[]{}<>".contains(&b)
    });
    let after = &text[host..];
    let ends = after
        .chars()
        .next()
        .is_none_or(|c| c.is_whitespace() || "/?#\"'`,;)|&\\".contains(c));
    let stop = after
        .find(|c: char| c == '@' || c.is_whitespace())
        .unwrap_or(after.len());
    examined(stop);
    host > 0 && ends && !after[stop..].starts_with('@')
}

/// Where the password reference is in `rest`, the text after a `://`, if it is `user:REFERENCE@host`.
fn password_reference(rest: &str) -> Option<std::ops::Range<usize>> {
    let user = braced(rest).unwrap_or_else(|| {
        run(rest, |b| {
            b.is_ascii_alphanumeric() || b"._~%+-$".contains(&b)
        })
    });
    let start = user + rest[user..].strip_prefix(':').map(|_| 1)?;
    let value = &rest[start..];
    let end = start + braced(value).or_else(|| dollar(value))?;
    let after = rest[end..].strip_prefix('@')?;
    host_follows(after).then_some(start..end)
}

/// `text` with each URL password that is only a reference replaced by `TAKEN`.
pub(super) fn without_url_references(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut copied = 0;
    // A reference holds no `://`, so no two of them overlap.
    for (i, scheme) in text.match_indices("://") {
        let at = i + scheme.len();
        if let Some(found) = password_reference(&text[at..]) {
            out.push_str(&text[copied..at + found.start]);
            out.push_str(TAKEN);
            copied = at + found.end;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_with_no_name_is_not_one() {
        assert_eq!(braced("${A:-}"), Some(6));
        assert_eq!(braced("${}"), None);
        assert_eq!(braced("${:-}"), None);
        assert_eq!(subscript("[k]"), Some(3));
        assert_eq!(subscript("[]"), None);
        assert_eq!(subscript("['']"), None);
    }

    #[test]
    fn a_slash_or_a_space_ends_the_search_for_the_closing_brace() {
        assert_eq!(closed_braces("${a-${b}}"), Some(9));
        assert_eq!(closed_braces("${a/b}"), None);
        assert_eq!(closed_braces("${a b}"), None);
        assert_eq!(closed_braces("${a\tb}"), None);
    }

    #[test]
    fn a_name_with_no_mark_and_no_subscript_is_left_to_the_label_rules() {
        assert_eq!(dollar("$ABC!"), Some(5));
        assert_eq!(dollar("$ABC"), None);
        assert_eq!(dollar("$ABC@host"), None);
    }

    #[test]
    fn a_host_is_at_least_one_byte() {
        assert!(host_follows("h/x"));
        assert!(!host_follows(""));
        assert!(!host_follows("/x"));
    }
}

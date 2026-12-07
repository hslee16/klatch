//! The matchers as they stood before their work was bounded (#2350), kept so a test can ask both the same
//! questions. Copied from the old code; do not tidy or "fix" them.

use super::{
    BLOB_LABELS, LABELS, SECRET_FIELDS, SHAPES, Shape, alnum, blank_templates, real_password,
    value_char, whole_label,
};

fn trim_value(word: &str) -> &str {
    word.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | ',' | ';' | ')' | '(' | '.'))
}

/// A value that is plainly a placeholder or a reference rather than a secret.
pub(super) fn placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    value.starts_with(['<', '{', '$', '*', '[', '(', '.', '>', '}'])
        || (value.starts_with('%') && (value.ends_with('%') || value.len() < 3))
        || value
            .chars()
            .all(|c| matches!(c, '*' | 'x' | 'X' | '.' | '#'))
        || matches!(
            lower.as_str(),
            "pass" | "password" | "secret" | "passwd" | "changeme" | "redacted"
        )
}

/// The text with a long bare token line glued to the long token that ends the line above it, so a value cut over
/// lines (a JWT in three pieces) is one value again.
pub(super) fn joined_lines(text: &str) -> Option<String> {
    let long_token = |s: &str| s.chars().count() >= 12 && s.chars().all(value_char);
    let mut lines: Vec<String> = Vec::new();
    let mut changed = false;
    for line in text.lines() {
        let bare = line.trim();
        let glue = long_token(bare)
            && lines
                .last()
                .is_some_and(|prev| prev.split_whitespace().next_back().is_some_and(long_token));
        if glue && let Some(prev) = lines.last_mut() {
            prev.truncate(prev.trim_end().len());
            prev.push_str(bare);
            changed = true;
        } else {
            lines.push(line.to_string());
        }
    }
    changed.then(|| lines.join("\n"))
}

/// `"refresh_token":"VALUE"`, `access_token=VALUE` or `id_token: VALUE` with a long value that has a digit and is
/// not a placeholder. The field name alone (`"grant_type":"refresh_token"`) or prose about it is not a match.
pub(super) fn secret_field(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    SECRET_FIELDS.iter().any(|field| {
        lower.match_indices(field).any(|(i, _)| {
            if lower[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphabetic())
            {
                return false;
            }
            let rest = text[i + field.len()..].trim_start_matches(['"', '\'', '`']);
            let rest = rest.trim_start_matches([' ', '\t']);
            let Some(rest) = rest.strip_prefix([':', '=']) else {
                return false;
            };
            let value: String = rest
                .trim_start_matches([' ', '\t', '"', '\'', '`'])
                .chars()
                .take_while(|c| value_char(*c))
                .collect();
            value.len() >= 20 && value.chars().any(|c| c.is_ascii_digit()) && !placeholder(&value)
        })
    })
}

/// `Shape::matches` for every shape: whether any matches.
pub(super) fn any_shape(text: &str) -> bool {
    SHAPES.iter().any(|s| matches(s, text))
}

fn matches(shape: &Shape, text: &str) -> bool {
    text.match_indices(shape.prefix).any(|(i, _)| {
        let standalone = text[..i].chars().next_back().is_none_or(|c| !alnum(c));
        let run = text[i + shape.prefix.len()..]
            .chars()
            .take_while(|c| (shape.class)(*c))
            .count();
        standalone && run >= shape.min
    })
}

/// `user:pa#ss@host`: a password that holds `#` or `?`, which cut the authority short above (#2073). The user must be a
/// plain name (so `host:8080?x=a@b` is not `user:password`), and a port followed by `?` or `#` is a port.
pub(super) fn unescaped_userinfo_password(rest: &str) -> bool {
    let token = rest.split(char::is_whitespace).next().unwrap_or("");
    let Some((info, _)) = token.split_once('@') else {
        return false;
    };
    let Some((user, pw)) = info.split_once(':') else {
        return false;
    };
    let plain_user = !user.is_empty()
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '%' | '+' | '-'));
    let after_digits = pw.trim_start_matches(|c: char| c.is_ascii_digit());
    let a_port = after_digits.len() < pw.len() && after_digits.starts_with(['?', '#']);
    plain_user && !pw.contains('/') && !a_port && real_password(pw)
}

/// A value that reads as a secret after a label: long enough, not a placeholder, and with a digit or a symbol
/// (so a hyphenated name or a path such as `billing-db` or `secret/prod/db` is not one). A URL is not a value
/// either: `url_or_command_password` judges the password inside it.
fn secret_looking(value: &str) -> bool {
    value.len() >= 8
        && !value.contains("://")
        && !placeholder(value)
        && value
            .chars()
            .any(|c| c.is_ascii_digit() || "!#%^&*+=~@$".contains(c))
}

/// The word right after a label and its separator (`:`, `=`, spaces, an opening quote).
fn word_after_label(rest: &str) -> &str {
    let first = rest
        .trim_start_matches([':', '=', ' ', '\t', '|', '"', '\'', '`'])
        .split_whitespace()
        .next()
        .unwrap_or("");
    trim_value(first)
}

/// A secret after a label such as `password`, `pw:`, `passphrase is`, `sessionid=` or `password = "..."`,
/// or a long base64 value after `token`.
pub(super) fn labelled_secret(text: &str) -> bool {
    let text = &blank_templates(text);
    let lower = text.to_ascii_lowercase();
    let plain = LABELS.iter().any(|label| {
        lower
            .match_indices(label)
            .filter(|(i, _)| whole_label(&lower, *i, label.len()))
            .any(|(i, _)| {
                // Only the rest of the label's own line: `kind: Secret` in YAML is not the label of a later line.
                let rest = text[i + label.len()..].lines().next().unwrap_or("");
                if secret_looking(word_after_label(rest)) {
                    return true;
                }
                // `password for the vault until Friday: X`, `passphrase is X`, `Passwort ... ist X`.
                let words: Vec<&str> = rest.split_whitespace().take(14).collect();
                words.windows(2).any(|w| {
                    let k = w[0].to_ascii_lowercase();
                    let marks = k.ends_with(':') || matches!(k.as_str(), "is" | "ist" | "=" | ":=");
                    marks && secret_looking(trim_value(w[1]))
                })
            })
    });
    plain
        || BLOB_LABELS.iter().any(|label| {
            lower
                .match_indices(label)
                .filter(|(i, _)| whole_label(&lower, *i, label.len()))
                .any(|(i, _)| long_base64(word_after_label(&text[i + label.len()..])))
        })
}

/// At least 40 characters of base64 with upper case, lower case and a digit: an encoded secret value.
fn long_base64(v: &str) -> bool {
    v.len() >= 40
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        && v.chars().any(|c| c.is_ascii_uppercase())
        && v.chars().any(|c| c.is_ascii_lowercase())
        && v.chars().any(|c| c.is_ascii_digit())
}

//! Owner decisions of 2026-12-08: a `$name` that mixes upper case, lower case and a digit is a password in a URL or a
//! command (#2351), and past 256 tokens that decode to printable text the scanner refuses the text instead of
//! skipping the rest (#2432). Every value is made up and assembled at run time.

use super::{EXAMINED, credential_kind};

/// A made-up name that mixes upper case, lower case and a digit.
fn mixed() -> String {
    ["$tr0", "ngPa", "ss9"].concat()
}

fn flagged(text: &str) -> bool {
    credential_kind(text).is_some()
}

#[test]
fn a_mixed_dollar_name_is_a_password_in_a_url_or_a_command() {
    let m = mixed();
    for text in [
        format!("postgres://app:{m}@db.example.com/x"),
        format!("postgres://app:{m}!@db.example.com/x"),
        format!("curl -u deploy:{m} https://x.example.com"),
        format!("curl --user deploy:{m} https://x.example.com"),
        format!("mysql -u root -p{m} appdb"),
        format!("run it with --password={m} please"),
    ] {
        assert!(flagged(&text), "accepted: {text}");
    }
}

#[test]
fn every_other_dollar_name_stays_a_reference() {
    let braced = format!("${{{}}}", &mixed()[1..]);
    for text in [
        format!("postgres://app:{braced}@db.example.com/x"),
        "postgres://app:$DB_PASSWORD@db.example.com/x".to_string(),
        "postgres://app:$dbpassword@db.example.com/x".to_string(),
        "postgres://app:$dbPass@db.example.com/x".to_string(),
        "postgres://app:$DBPASS2@db.example.com/x".to_string(),
        "postgres://app:$dbpass2@db.example.com/x".to_string(),
        "postgres://app:$(vault read x)@db.example.com/x".to_string(),
        "curl -u deploy:$TOKEN https://x.example.com".to_string(),
        format!("curl -u deploy:{braced} https://x.example.com"),
    ] {
        assert!(!flagged(&text), "refused: {text}");
    }
}

#[test]
fn after_a_label_a_dollar_name_is_unchanged() {
    let m = mixed();
    for text in [
        format!("pw: {m}"),
        format!("pass = {m}"),
        format!("secret: {m}"),
        format!("MYSQL_PWD={m} mysql -u root"),
    ] {
        assert!(!flagged(&text), "refused: {text}");
    }
}

/// Base64 of "hello world hello!": printable once decoded.
const PADDING: &str = "aGVsbG8gd29ybGQgaGVsbG8h";

/// Base64 of a made-up GitHub token.
fn wrapped_token() -> String {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in token.as_bytes().chunks(3) {
        let n = chunk.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(table[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

#[test]
fn long_words_that_do_not_decode_never_use_up_the_cap() {
    let text = format!("{}{}", "abcdefghijklmnop ".repeat(600), wrapped_token());
    assert_eq!(credential_kind(&text), Some("a GitHub token"));
}

#[test]
fn a_wrapped_token_within_the_cap_is_found() {
    let text = format!("{}{}", format!("{PADDING} ").repeat(255), wrapped_token());
    assert_eq!(credential_kind(&text), Some("a GitHub token"));
}

#[test]
fn past_the_cap_of_decodable_tokens_the_text_is_refused_with_a_reason() {
    let text = format!("{}{}", format!("{PADDING} ").repeat(300), wrapped_token());
    let kind = credential_kind(&text).expect("fails closed");
    assert!(kind.contains("too many"), "{kind}");
    // Padding alone, with no credential anywhere, is refused the same way.
    let only = format!("{PADDING} ").repeat(257);
    assert!(credential_kind(&only).is_some_and(|k| k.contains("too many")));
    // And exactly at the cap it is not.
    assert_eq!(credential_kind(&format!("{PADDING} ").repeat(256)), None);
}

#[test]
fn many_long_words_that_are_not_text_pass() {
    for text in [
        "abcdefghijklmnop ".repeat(2000),
        "0123456789abcdef0123456789abcdef ".repeat(1000),
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08\n".repeat(400),
    ] {
        assert_eq!(credential_kind(&text), None);
    }
}

/// Bytes looked at to scan `text`, whatever the verdict.
fn spent(text: &str) -> usize {
    EXAMINED.with(|e| e.set(0));
    let _ = credential_kind(text);
    EXAMINED.with(std::cell::Cell::get)
}

#[test]
fn the_decode_count_is_bounded_whatever_the_text_holds() {
    const PER_BYTE: usize = 8;
    let cap = 64 * 1024;
    let texts = [
        format!("{PADDING} ").repeat(cap / (PADDING.len() + 1)),
        "abcdefghijklmnop ".repeat(cap / 17),
        "a".repeat(4096) + &" a".repeat(cap / 2 - 2048),
        format!("pw: {PADDING} ").repeat(cap / (PADDING.len() + 5)),
        format!("{}x://u:y@h ", PADDING).repeat(cap / (PADDING.len() + 12)),
    ];
    for text in texts {
        let text = &text[..text.len().min(cap)];
        let bound = (256 + 4) * PER_BYTE * text.len();
        let n = spent(text);
        assert!(n <= bound, "{n} bytes examined, bound {bound}");
    }
}

//! #3237: no listed secret gets past the scrub match, and no hidden value is printed by the settings diff.
//! klatch rewrites no text to scrub it: a match refuses the text, so there is nothing to run twice. The one rewriting
//! redactor is the settings diff `klatch init` prints.

#[allow(dead_code)]
#[path = "../../src/init/diff.rs"]
mod settings;

use hegel::TestCase;
use hegel::generators as gs;
use klatch::domain::{LabelChain, Screened, credential_kind, screen};

/// Characters a secret can be disguised with that draw nothing: zero width space, joiner, word joiner, soft hyphen.
const UNSEEN: [char; 4] = ['\u{200b}', '\u{200d}', '\u{2060}', '\u{ad}'];
/// What can stand where a term has a space.
const BLANKS: [&str; 5] = [" ", "  ", "\n", "\t", " \r\n "];
const WORDS: [&str; 5] = ["zephyr", "Quartz", "mnemo", "vault7", "orchid"];

fn pick(tc: &TestCase, len: usize) -> usize {
    usize::from(tc.draw(gs::integers::<u8>().max_value(len as u8 - 1)))
}

fn filler(tc: &TestCase) -> String {
    tc.draw(gs::text()).chars().take(60).collect()
}

/// `secret` with its case flipped here and there, unseen characters inside it and, for each space, some other blank.
fn disguised(tc: &TestCase, secret: &str) -> String {
    let mut out = String::new();
    for c in secret.chars() {
        if c == ' ' {
            out.push_str(BLANKS[pick(tc, BLANKS.len())]);
            continue;
        }
        if tc.draw(gs::booleans()) {
            out.push(UNSEEN[pick(tc, UNSEEN.len())]);
        }
        if tc.draw(gs::booleans()) {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[hegel::test]
fn a_listed_term_is_denied_however_it_is_disguised_and_the_reason_never_carries_one(tc: TestCase) {
    let count = 1 + pick(&tc, 3);
    let terms: Vec<(String, String)> = (0..count)
        .map(|n| {
            let mut term = WORDS[pick(&tc, WORDS.len())].to_string();
            if tc.draw(gs::booleans()) {
                term = format!("{term} {}", WORDS[pick(&tc, WORDS.len())]);
            }
            (format!("rule{n}"), term)
        })
        .collect();
    let secret = &terms[pick(&tc, terms.len())].1;
    let text = format!("{} {} {}", filler(&tc), disguised(&tc, secret), filler(&tc));
    let chain = LabelChain::default();
    let found = screen(&text, "private", "public", &chain, &terms);
    let Some(Screened::Deny(reason)) = found else {
        panic!("not denied: {text:?} against {terms:?} gave {found:?}");
    };
    assert!(reason.starts_with("scrub:rule"), "{reason}");
    for (_, term) in &terms {
        assert!(
            !reason.to_lowercase().contains(&term.to_lowercase()),
            "the reason carries a term: {reason}"
        );
    }
}

/// (prefix, body length, body alphabet) of some of the fixed credential shapes.
const SHAPED: [(&str, usize, &str); 5] = [
    ("npm_", 36, "aB3"),
    ("AKIA", 16, "Q7Z"),
    ("ghp_", 30, "x9K"),
    ("xoxb-", 10, "a1-"),
    ("sk_live_", 16, "m4N"),
];

#[hegel::test]
fn a_shaped_credential_is_recognised_in_any_text_and_its_kind_never_carries_it(tc: TestCase) {
    let (prefix, min, alphabet) = SHAPED[pick(&tc, SHAPED.len())];
    let chars: Vec<char> = alphabet.chars().collect();
    let length = min + pick(&tc, 8);
    let body: String = (0..length).map(|_| chars[pick(&tc, chars.len())]).collect();
    let secret = format!("{prefix}{body}");
    let mut written = String::new();
    for c in secret.chars() {
        written.push(c);
        if tc.draw(gs::booleans()) {
            written.push(UNSEEN[pick(&tc, UNSEEN.len())]);
        }
    }
    let text = format!("{}\n {written} \n{}", filler(&tc), filler(&tc));
    let kind = credential_kind(&text);
    assert!(kind.is_some(), "not recognised: {text:?}");
    assert!(!kind.unwrap_or_default().contains(&body), "{kind:?}");
}

/// A settings value holding `secret`, nested some way down.
fn holding(tc: &TestCase, secret: &str) -> serde_json::Value {
    use serde_json::json;
    match pick(tc, 4) {
        0 => json!(secret),
        1 => json!({ "TOKEN": secret }),
        2 => json!([secret, { "nested": [secret] }]),
        _ => json!({ "hooks": secret }),
    }
}

/// A settings file: some keys around `hooks` (before and after it when sorted), each holding a secret.
fn settings_file(tc: &TestCase, secrets: &mut Vec<String>) -> String {
    let mut file = serde_json::Map::new();
    for key in ["apiKeyHelper", "env", "statusLine", "zzz"] {
        if tc.draw(gs::booleans()) {
            let secret = format!("S3CRET-{}-{}", secrets.len(), pick(tc, 3));
            file.insert(key.to_string(), holding(tc, &secret));
            secrets.push(secret);
        }
    }
    if tc.draw(gs::booleans()) {
        let command = format!("run-{}", pick(tc, 3));
        file.insert("hooks".into(), serde_json::json!({ "Stop": [command] }));
    }
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

#[hegel::test]
fn the_settings_diff_prints_no_value_from_outside_hooks(tc: TestCase) {
    let mut secrets = Vec::new();
    let old = settings_file(&tc, &mut secrets);
    let new = settings_file(&tc, &mut secrets);
    let shown = settings::settings_diff(&old, &new);
    for secret in &secrets {
        assert!(
            !shown.contains(secret.as_str()),
            "{secret} printed:\n{shown}\nold:\n{old}\nnew:\n{new}"
        );
    }
}

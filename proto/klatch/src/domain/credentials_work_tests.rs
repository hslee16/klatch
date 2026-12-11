//! The scanner's work grows in step with the text (#2350). Work is counted as bytes the matchers look at, never
//! timed, so a loaded machine changes nothing.

use super::{EXAMINED, credential_kind};

/// The post cap: the longest text a member can have scanned.
const POST: usize = 32 * 1024;

/// What one pass over a text may cost per byte of it, over every matcher together.
const PER_BYTE: usize = 8;

/// `head` followed by `unit` repeated up to `len` bytes.
fn fill(head: &str, unit: &str, len: usize) -> String {
    let mut s = head.to_string();
    while s.len() + unit.len() <= len {
        s.push_str(unit);
    }
    s
}

/// The bytes looked at to scan `text`, which carries no credential.
fn work(text: &str) -> usize {
    EXAMINED.with(|e| e.set(0));
    // `str::floor_char_boundary` is unstable before Rust 1.91 and the declared minimum is 1.89.
    let cut = (0..=60.min(text.len()))
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0);
    assert_eq!(credential_kind(text), None, "{}", &text[..cut]);
    EXAMINED.with(std::cell::Cell::get)
}

/// Texts that made one matcher rescan the rest of the text at every hit.
fn crafted(len: usize) -> Vec<(&'static str, String)> {
    let half = |unit: &str| unit.repeat(len / 2 / unit.len());
    vec![
        ("a label", fill("", "pw:", len)),
        ("a key prefix", fill("x", "AKIA", len)),
        ("a token label", fill("", "token=", len)),
        ("a secret field", fill("", "refresh_token=", len)),
        ("a url scheme", fill("", "a://", len)),
        ("a url reference", fill("", "a://u:${A:-}@h", len)),
        ("a url reference then no at", fill("a://u:${A}@h", "y", len)),
        ("a url of subscripts", fill("a://u:$a", "[b]", len)),
        ("a dollar after a label", fill("", "$pass", len)),
        ("an opening angle after a label", fill("", "pw:<", len)),
        (
            "a long dollar name",
            format!("{} ${}", half("pw:"), half("y")),
        ),
        ("a name that ends a longer one", fill("", "xxsecret= ", len)),
        ("a token then hex", fill("", "token:0a", len)),
        ("bearer", fill("", "bearer ", len)),
        ("basic", fill("", "authorization:basic ", len)),
        ("full width", fill("", "ＡＫＩＡ-", len)),
        ("short lines", fill("", "abcdefghijkl\n", len)),
        (
            "labels then blanks",
            format!("{}{}x", half("pw:"), half(" ")),
        ),
        (
            "labels then brackets",
            format!("{}{}", half("pw:"), half(")")),
        ),
        (
            "labels then an opening bracket word",
            format!("{} {}x", half("pw:"), half("(")),
        ),
        (
            "labels then long words",
            fill(&half("pw:"), &format!(" {}", "y".repeat(999)), len),
        ),
    ]
}

#[test]
fn crafted_text_costs_a_few_passes_not_one_per_hit() {
    for (name, text) in crafted(POST) {
        let spent = work(&text);
        // The plain match, and the line-joined and spaced-out forms.
        let bound = 3 * PER_BYTE * text.len();
        assert!(
            spent <= bound,
            "{name}: {spent} bytes examined, bound {bound}"
        );
    }
}

#[test]
fn twice_the_text_is_about_twice_the_work() {
    for ((name, short), (_, long)) in crafted(POST / 2).into_iter().zip(crafted(POST)) {
        let (a, b) = (work(&short), work(&long));
        assert!(
            b <= a * 5 / 2,
            "{name}: {a} bytes examined, then {b} for twice the text"
        );
    }
}

#[test]
fn each_decodable_token_costs_one_more_such_pass_and_no_more() {
    // Base64 of "hello world hello!": printable once decoded, so each token makes one more text to match.
    let tokens = "aGVsbG8gd29ybGQgaGVsbG8h ".repeat(32);
    for unit in ["pw:", "token=", "a://"] {
        let text = fill(&tokens, unit, POST);
        let spent = work(&text);
        let bound = (32 + 3) * PER_BYTE * text.len();
        assert!(
            spent <= bound,
            "{unit}: {spent} bytes examined, bound {bound}"
        );
    }
}

/// The bound is on rereading, never on how far a value is read: what sits at the far end of a long run is found.
#[test]
fn a_secret_at_the_far_end_of_a_long_run_is_still_found() {
    let long = "a".repeat(POST / 2);
    for text in [
        format!("pw:{long}7"),
        format!("{}7", fill("", "pw:", POST / 2)),
        format!("password is ((({long}7)))"),
        format!("refresh_token={long}7"),
        format!("{}7", fill("", "refresh_token=", POST / 2)),
        format!("token={}Zq8", "Ab".repeat(POST / 4)),
        format!("a://u:{long}#@host"),
        format!("{}pw: Zq8rT2vK9m", fill("", "pw: ", POST / 2)),
    ] {
        assert!(credential_kind(&text).is_some(), "{}", &text[..40]);
    }
}

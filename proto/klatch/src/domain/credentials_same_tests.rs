//! Bounding the scanner's work (#2350) changed no answer: each matcher that was rewritten gives, over many texts
//! built from the pieces the rules look for, what the old code kept in `credentials_reference.rs` gives.

use super::reference;
use super::{SHAPES, joined_lines, labelled_secret, secret_field, unescaped_userinfo_password};

/// Pieces that make a rule start, go on, or stop.
const PIECES: &[&str] = &[
    "pw",
    "pass",
    "password",
    "passphrase",
    "secret",
    "sessionid",
    "token",
    "apikey",
    "api_key",
    "PASSWORD",
    "refresh_token",
    "client_secret",
    "AKIA",
    "ASIA",
    "npm_",
    "ghp_",
    "sk-",
    "sk_live_",
    "xoxb-",
    "AIza",
    "github_pat_",
    "://",
    "a://",
    "@",
    ":",
    "=",
    ":=",
    " ",
    "  ",
    "\t",
    "\n",
    "\r\n",
    "\r",
    "\u{a0}",
    "\u{3000}",
    "|",
    "\"",
    "'",
    "`",
    ",",
    ";",
    "(",
    ")",
    ".",
    "..",
    "is",
    "IST",
    "mysql_pwd",
    "secret_access_key",
    "[",
    "]",
    ">",
    "{{",
    "}}",
    "{",
    "<",
    "$",
    "*",
    "%",
    "x",
    "X",
    "#",
    "?",
    "/",
    "+",
    "-",
    "_",
    "~",
    "!",
    "^",
    "&",
    "0",
    "7",
    "123456",
    "Ab3",
    "Zq8rT2vK9mLw4xP7",
    "abcdefgh",
    "ABCDEFGHIJKLMNOPQRSTUVWX",
    "abcdefghijklmnopqrstuvwxyz0123456789",
    "changeme",
    "redacted",
    "é",
    "ß",
];

/// A repeatable stream of numbers (xorshift), so a failure is the same on every run.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    /// A text of pieces. Some rounds draw from a few pieces only, so long words and runs come up often.
    fn text(&mut self) -> String {
        let few = self.below(3) == 0;
        let pool: Vec<&str> = (0..if few { 2 + self.below(5) } else { PIECES.len() })
            .map(|i| PIECES[if few { self.below(PIECES.len()) } else { i }])
            .collect();
        (0..1 + self.below(60))
            .map(|_| pool[self.below(pool.len())])
            .collect()
    }
}

/// Texts per run, and how often each matcher must have said yes and no for the comparison to mean something.
const ROUNDS: usize = 40_000;

fn same(name: &str, at_least: usize, new: fn(&str) -> bool, old: fn(&str) -> bool) {
    let mut seeded = Seeded(0x2350_2350_2350_2350);
    let mut yes = 0;
    for _ in 0..ROUNDS {
        let text = seeded.text();
        let expected = old(&text);
        assert_eq!(new(&text), expected, "{name}: {text:?}");
        yes += usize::from(expected);
    }
    assert!(
        yes >= at_least && ROUNDS - yes >= at_least,
        "{name}: only {yes} of {ROUNDS} texts matched"
    );
}

#[test]
fn a_labelled_secret_is_found_in_the_same_texts() {
    same("labelled", 500, labelled_secret, reference::labelled_secret);
    // The label first, so most rounds reach the value rules.
    let mut seeded = Seeded(0x0350_2350_2350_0001);
    for _ in 0..ROUNDS {
        for label in ["pw:", "password ", "token=", "secret is "] {
            let text = format!("{label}{}", seeded.text());
            assert_eq!(
                labelled_secret(&text),
                reference::labelled_secret(&text),
                "{text:?}"
            );
        }
    }
}

#[test]
fn a_secret_field_is_found_in_the_same_texts() {
    let mut seeded = Seeded(0x0350_2350_2350_0002);
    let mut yes = 0;
    for _ in 0..ROUNDS {
        for field in ["refresh_token=", "client_secret: ", "id_token\":\""] {
            let text = format!("{field}{}{field}{}", seeded.text(), seeded.text());
            let expected = reference::secret_field(&text);
            assert_eq!(secret_field(&text), expected, "{text:?}");
            yes += usize::from(expected);
        }
    }
    assert!(yes >= 500, "only {yes} matched");
}

#[test]
fn a_userinfo_password_is_found_in_the_same_texts() {
    let mut seeded = Seeded(0x0350_2350_2350_0003);
    let mut yes = 0;
    for _ in 0..ROUNDS {
        for head in ["", "user:", "u.s:pa#"] {
            for text in [
                format!("{head}{}", seeded.text()),
                format!("{head}{}@{}", seeded.text(), seeded.text()),
            ] {
                let expected = reference::unescaped_userinfo_password(&text);
                assert_eq!(unescaped_userinfo_password(&text), expected, "{text:?}");
                yes += usize::from(expected);
            }
        }
    }
    assert!(yes >= 500, "only {yes} matched");
}

#[test]
fn a_shape_is_found_in_the_same_texts() {
    same(
        "shapes",
        100,
        |t| SHAPES.iter().any(|s| s.matches(t)),
        reference::any_shape,
    );
}

#[test]
fn cut_lines_are_joined_the_same_way() {
    let mut seeded = Seeded(0x0350_2350_2350_0004);
    let mut joined = 0;
    for _ in 0..ROUNDS {
        let lines = [
            "abcdefghijkl",
            "  Zq8rT2vK9mLw4xP7 ",
            "a b",
            "",
            "key: abcdefghijkl",
        ];
        let mut text: Vec<String> = (0..1 + seeded.below(8))
            .map(|_| lines[seeded.below(lines.len())].to_string())
            .collect();
        text.push(seeded.text());
        let text = text.join("\n");
        let expected = reference::joined_lines(&text);
        assert_eq!(joined_lines(&text), expected, "{text:?}");
        joined += usize::from(expected.is_some());
    }
    assert!(joined >= 500, "only {joined} joined");
}

/// The pieces of the label rules at the lengths where they turn: the 8 of a labelled value, the 20 of a field value,
/// the 40 of a base64 value and the fourteen words of a line.
#[test]
fn the_limits_of_the_label_rules_are_where_they_were() {
    for n in 0..48 {
        let value: String = "aB3".chars().cycle().take(n).collect();
        for text in [
            format!("pw:{value}"),
            format!("pw:pw:((({value}))).."),
            format!("token={value}"),
            format!("token\n\n  {value}"),
            format!("secret_key={value}"),
        ] {
            assert_eq!(
                labelled_secret(&text),
                reference::labelled_secret(&text),
                "{text:?}"
            );
            assert_eq!(
                secret_field(&text),
                reference::secret_field(&text),
                "{text:?}"
            );
        }
    }
    for words in 0..18 {
        let filler = "word ".repeat(words);
        for text in [
            format!("password {filler}is Zq8rT2vK9m"),
            format!("pw:x{filler}is Zq8rT2vK9m"),
            format!("password {filler}is\nZq8rT2vK9m"),
        ] {
            assert_eq!(
                labelled_secret(&text),
                reference::labelled_secret(&text),
                "{text:?}"
            );
        }
    }
}

//! The lexer edge cases with what rustc reads in them, and the check that runs them.

use super::lex::{ids, strings, strip_comments};

type LexerCase = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

/// `(what, source, identifiers, strings)`; see `lexer_cases`.
const LEXER_CASES: &[LexerCase] = &[
    (
        "an escaped quote in a string",
        "let a = \"x\\\"y\"; let z = 1;",
        &["let", "a", "let", "z"],
        &["x\\\"y"],
    ),
    (
        "a backslash at the end of a string",
        "let a = \"x\\\\\"; tail",
        &["let", "a", "tail"],
        &["x\\\\"],
    ),
    ("a raw string", "r\"a\\\"; tail", &["tail"], &["a\\"]),
    (
        "a raw string with one hash holding a quote",
        "r#\"a\"b\"#; tail",
        &["tail"],
        &["a\"b"],
    ),
    (
        "a raw string with two hashes holding a quote and one hash",
        "r##\"a\"#b\"##; tail",
        &["tail"],
        &["a\"#b"],
    ),
    (
        "a raw string with three hashes",
        "r###\"a\"##b\"###; tail",
        &["tail"],
        &["a\"##b"],
    ),
    ("a byte string", "b\"x\\\"y\"; tail", &["tail"], &["x\\\"y"]),
    (
        "a raw byte string",
        "br#\"a\"b\"#; tail",
        &["tail"],
        &["a\"b"],
    ),
    ("a C string", "c\"x\\\"y\"; tail", &["tail"], &["x\\\"y"]),
    (
        "an empty C string",
        "let _b = c\"\"; tail",
        &["let", "_b", "tail"],
        &[""],
    ),
    (
        "a raw C string ending in a backslash",
        "let _a = cr\"\\\"; let _b = c\"\"; tail",
        &["let", "_a", "let", "_b", "tail"],
        &["\\", ""],
    ),
    (
        "a raw C string with a hash",
        "cr#\"a\"b\"#; tail",
        &["tail"],
        &["a\"b"],
    ),
    ("a byte char", "b'\\''; tail", &["tail"], &[]),
    ("a byte char holding a quote", "b'\"'; tail", &["tail"], &[]),
    (
        "a char holding an escaped quote",
        "quotes! { '\\'', '\"' } after",
        &["quotes", "after"],
        &[],
    ),
    (
        "an escaped quote char, a comma and a double quote char, then a string",
        "quotes!{'\\'','\"'} libc_after; let s = \"str\"; last",
        &["quotes", "libc_after", "let", "s", "last"],
        &["str"],
    ),
    (
        "a char holding a double quote",
        "let c = '\"'; after",
        &["let", "c", "after"],
        &[],
    ),
    (
        "a char holding a backslash",
        "let b = '\\\\'; next",
        &["let", "b", "next"],
        &[],
    ),
    (
        "a unicode escape char",
        "let u = '\\u{1F600}'; next",
        &["let", "u", "next"],
        &[],
    ),
    (
        "a multi-byte char",
        "let e = 'é'; next",
        &["let", "e", "next"],
        &[],
    ),
    (
        "a char holding a slash then a comment",
        "let c = '/'; // x\n y",
        &["let", "c", "y"],
        &[],
    ),
    (
        "lifetimes are not chars",
        "fn f<'a>(x: &'a str) -> char { 'x' }",
        &["fn", "f", "x", "str", "char"],
        &[],
    ),
    (
        "a lifetime before a char",
        "fn f<'a, 'b>() { let c = 'b'; d }",
        &["fn", "f", "let", "c", "d"],
        &[],
    ),
    (
        "a static lifetime",
        "let s: &'static str = \"s\"; after",
        &["let", "s", "str", "after"],
        &["s"],
    ),
    (
        "a loop label",
        "'outer: loop { break 'outer; } after",
        &["loop", "break", "after"],
        &[],
    ),
    (
        "a raw identifier",
        "let r#type = 1; r#loop(); after",
        &["let", "type", "loop", "after"],
        &[],
    ),
    (
        "a nested block comment",
        "/* a /* b */ still a comment */ real",
        &["real"],
        &[],
    ),
    (
        "a deeper block comment",
        "/* 1 /* 2 /* 3 */ 2 */ 1 */ real",
        &["real"],
        &[],
    ),
    (
        "a block comment with a quote",
        "/* \" */ real",
        &["real"],
        &[],
    ),
    (
        "a line comment with a quote",
        "// \" x\n real",
        &["real"],
        &[],
    ),
    (
        "// in a string",
        "let s = \"//\"; after",
        &["let", "s", "after"],
        &["//"],
    ),
    (
        "/* in a string",
        "let s = \"/*\"; after",
        &["let", "s", "after"],
        &["/*"],
    ),
    (
        "/* in a raw string",
        "let s = r#\"/*\"#; after",
        &["let", "s", "after"],
        &["/*"],
    ),
    (
        "a number with a suffix",
        "let n = 0x1F_u32; after",
        &["let", "n", "after"],
        &[],
    ),
    (
        "a float",
        "let n = 1.5e3; after",
        &["let", "n", "after"],
        &[],
    ),
    (
        "a shebang line holding a quote",
        "#!/x\"\nlet a = 1;",
        &["let", "a"],
        &[],
    ),
    (
        "a shebang with env and no quote",
        "#!/usr/bin/env run\nlet a = 1;",
        &["let", "a"],
        &[],
    ),
    (
        "an inner attribute is not a shebang",
        "#![allow(dead_code)]\nlet a = 1;",
        &["allow", "dead_code", "let", "a"],
        &[],
    ),
    (
        "a shebang before an inner attribute",
        "#!/usr/bin/env x\n#![allow(a)]\nz",
        &["allow", "a", "z"],
        &[],
    ),
    (
        "a #! that is not on the first line is not a shebang",
        "x\n#!/y\"\nz\"",
        &["x", "y"],
        &["\nz"],
    ),
    (
        "a left-to-right mark between words",
        "a\u{200e}b",
        &["a", "b"],
        &[],
    ),
    (
        "a right-to-left mark between words",
        "a\u{200f}b",
        &["a", "b"],
        &[],
    ),
    (
        "a next-line character between words",
        "a\u{85}b",
        &["a", "b"],
        &[],
    ),
    (
        "a line separator between words",
        "a\u{2028}b",
        &["a", "b"],
        &[],
    ),
    (
        "a paragraph separator between words",
        "a\u{2029}b",
        &["a", "b"],
        &[],
    ),
    (
        "a string over lines",
        "let s = \"a\\nb\"; after",
        &["let", "s", "after"],
        &["a\\nb"],
    ),
    (
        "an identifier ending in r before a string, at the start of the source",
        "xr\"\\\" // \"; tail",
        &["xr", "tail"],
        &["\\\" // "],
    ),
    (
        "a Kelvin sign, which rustc reads as a capital K (#1790)",
        "libc::SOC\u{212A}_STREAM",
        &["libc", "SOCK_STREAM"],
        &[],
    ),
    (
        "a fullwidth letter",
        "libc::SOC\u{FF2B}_STREAM",
        &["libc", "SOCK_STREAM"],
        &[],
    ),
    (
        "a mathematical bold letter and a circled letter",
        "libc::SOC\u{1D40A}_STREAM libc::SOC\u{24C0}_DGRAM",
        &["libc", "SOCK_STREAM", "libc", "SOCK_DGRAM"],
        &[],
    ),
    (
        "a long s and a mathematical digit",
        "\u{17F}ocket x\u{1D7CF}",
        &["socket", "x1"],
        &[],
    ),
    (
        "a Kelvin sign in a raw identifier",
        "r#SOC\u{212A}_STREAM",
        &["SOCK_STREAM"],
        &[],
    ),
    (
        "a Kelvin sign in a string is not an identifier and is left alone",
        "\"SOC\u{212A}\"",
        &[],
        &["SOC\u{212A}"],
    ),
];

/// Lexer edge cases with what rustc reads in them: `(what, source, identifiers, strings)`. Every string and char literal
/// form, nested comments, raw identifiers, lifetimes against chars. A lexer that gets out of step after one of them hides
/// the code that follows (#1783).
pub fn lexer_cases() -> Vec<(
    &'static str,
    &'static str,
    Vec<&'static str>,
    Vec<&'static str>,
)> {
    LEXER_CASES
        .iter()
        .map(|(what, src, ids, strs)| (*what, *src, ids.to_vec(), strs.to_vec()))
        .collect()
}

/// Run every lexer case: the identifiers and the strings must be exactly what rustc reads. The item and path cases of
/// `item_cases` run here too, so every test binary that includes the scanner runs them (#1841).
pub fn check_lexer_cases() {
    super::item_cases::check_item_cases();
    check_unterminated_raw_strings();
    check_lookalike_findings();
    for (what, src, want_ids, want_strs) in lexer_cases() {
        let got: Vec<String> = ids(src).into_iter().map(|(_, s)| s).collect();
        assert_eq!(got, want_ids, "identifiers of {what}: {src}");
        assert_eq!(strings(src), want_strs, "strings of {what}: {src}");
        // strip_comments keeps the strings and loses the comments, on the same lines
        let stripped = strip_comments(src);
        assert_eq!(
            stripped.lines().count(),
            src.lines().count(),
            "lines of {what}"
        );
        let got2: Vec<String> = ids(&stripped).into_iter().map(|(_, s)| s).collect();
        assert_eq!(got2, want_ids, "identifiers of the stripped {what}: {src}");
    }
}

/// A name spelled with a Unicode lookalike of an ASCII letter is the same finding as the ASCII spelling (#1790 item 9):
/// U+212A KELVIN SIGN is the capital K to rustc, so `SOC\u{212A}_STREAM` is `SOCK_STREAM`.
pub fn check_lookalike_findings() {
    let ascii = super::rules::findings("fn f() { let _ = libc::SOCK_STREAM; }");
    assert!(!ascii.is_empty(), "the plain spelling is not a finding");
    for lookalike in ['\u{212A}', '\u{FF2B}', '\u{1D40A}', '\u{1D4A6}', '\u{24C0}'] {
        let src = format!("fn f() {{ let _ = libc::SOC{lookalike}_STREAM; }}");
        assert_eq!(
            super::rules::findings(&src).len(),
            ascii.len(),
            "U+{:04X} hides SOCK_STREAM",
            lookalike as u32
        );
    }
}

/// Many unterminated raw string openers must not make the lexer quadratic (#1787 item 9): each `r#"` used to search the
/// rest of the source for a closer that is not there. The bound is far above the linear time and far below the quadratic.
pub fn check_unterminated_raw_strings() {
    let src = "r#\"".repeat(30_000);
    let start = std::time::Instant::now();
    let toks = super::lex::tokenize(&src);
    let stripped = strip_comments(&src);
    let took = start.elapsed();
    assert!(
        took < std::time::Duration::from_secs(2),
        "30000 unterminated raw strings took {took:?}"
    );
    assert_eq!(stripped, src, "strip_comments keeps unterminated openers");
    assert!(!toks.is_empty());
    // an opener with fewer hashes than one that found no closer is still searched (here its closer is the second `"#`)
    let mixed = "r#\"b\"# r#\"c\"# r###\" x";
    assert_eq!(strings(mixed), vec!["b", "c", " x"]);
}

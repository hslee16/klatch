//! The scanner never panics on a cut or malformed source (#1844). A panic fails the guard loudly rather than passing, so
//! this was never wrong today, but a guard that dies on an unclosed group cannot be trusted on a file being edited.

use super::allowlist::rel_in;
use super::{raw_echoes, scanned_sources};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The scanned source whose path ends with `suffix`.
fn source_of(suffix: &str) -> (String, String) {
    scanned_sources()
        .into_iter()
        .find(|(_, file, _)| file.ends_with(suffix))
        .map(|(_, file, src)| (file, src))
        .unwrap_or_else(|| panic!("{suffix} is not a scanned file"))
}

/// The byte offsets, at char boundaries, of `src` cut at the `n`th char.
fn cut_at_char(src: &str, n: usize) -> usize {
    src.char_indices().nth(n).map_or(src.len(), |(i, _)| i)
}

fn panics(file: &str, src: &str) -> bool {
    catch_unwind(AssertUnwindSafe(|| raw_echoes(file, src))).is_err()
}

#[test]
fn the_two_cuts_the_differential_run_found_do_not_panic() {
    // "truncations of tracked files (domain/error.rs cut at char 3110, gateway/gateway/roles.rs cut at 14931)" (#1844)
    for (suffix, chars) in [
        ("domain/error.rs", 3110),
        ("gateway/gateway/roles.rs", 14931),
    ] {
        let (file, src) = source_of(suffix);
        let cut = &src[..cut_at_char(&src, chars)];
        assert!(!panics(&file, cut), "{suffix} cut at char {chars} panics");
    }
}

#[test]
fn malformed_sources_with_an_unclosed_group_do_not_panic() {
    let snippets = [
        "(",
        "{",
        "[",
        "fn f(",
        "fn f() {",
        "fn f() { Error::Invalid(",
        "fn f() { Error::Invalid(format!(",
        "fn f() { Error::Invalid(format!(\"{x}\"",
        "fn f() { Err(",
        "fn f(a: &str) { Err(Error::Invalid(format!(\"bad {a}\")",
        "fn f() { let m = format!(",
        "fn f() { write!(",
        "fn f() { rpc_error(INVALID_PARAMS, format!(\"x {}\", a.b",
        "Error::Invalid(format!(\"{}\", x)) }",
        "fn f() { x.map_err(|e| Error::Invalid(format!(\"{e}\")",
        "fn f() { match x { A => Error::Backend(format!(\"{}\", y",
        "fn f() { println!(\"{}\",",
        "#[cfg(test)] mod t { fn f() { Err(",
        "#[cfg(test)]",
        "#![cfg(test)]",
        "macro_rules! m { ($x:expr) => { Error::Invalid(format!(\"{}\", $x",
    ];
    for file in ["gateway/x.rs", "domain/error.rs"] {
        for s in snippets {
            assert!(!panics(file, s), "{file}: {s:?} panics");
        }
    }
}

#[test]
fn no_prefix_of_a_scanned_source_panics() {
    // every few chars of the smaller sources (the sweep over all of them is the differential run of the ticket)
    let mut bad = Vec::new();
    for suffix in ["domain/error.rs", "gateway/gateway/roles.rs"] {
        let (file, src) = source_of(suffix);
        let step = 37;
        let mut at = 0;
        while at < src.chars().count() {
            let cut = cut_at_char(&src, at);
            if panics(&file, &src[..cut]) {
                bad.push(format!("{suffix}@{at}"));
            }
            at += step;
        }
        // and the very ends
        for n in [0, 1, 2, 3] {
            if panics(&file, &src[..cut_at_char(&src, n)]) {
                bad.push(format!("{suffix}@{n}"));
            }
        }
    }
    assert!(bad.is_empty(), "prefixes that panic: {bad:?}");
}

#[test]
fn a_cut_right_after_an_opening_bracket_never_panics() {
    // the unclosed group whose opener is the last token is the shape #1844 suspected; a sweep of all 40102 such cuts in every
    // scanned file found none (2026-12-02, 40 s), so every 20th is kept here to stay fast
    let mut bad = Vec::new();
    let mut seen = 0usize;
    for (_, file, src) in scanned_sources() {
        for (i, c) in src.char_indices() {
            if !matches!(c, '(' | '[' | '{' | '<' | ',') {
                continue;
            }
            seen += 1;
            if seen.is_multiple_of(20) && panics(&file, &src[..i + c.len_utf8()]) {
                bad.push(format!("{file}@{i}"));
            }
        }
    }
    assert!(seen > 20_000, "the sources hold {seen} such cuts");
    assert!(bad.is_empty(), "cuts that panic: {bad:?}");
}

#[test]
fn seeded_token_soups_never_panic() {
    // "random token soups" (#1844): short strings of the tokens the scanner reads, in an order that makes no program
    const WORDS: &[&str] = &[
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        ";",
        ",",
        ".",
        "::",
        "!",
        "&",
        "|",
        "=>",
        "=",
        "+",
        "fn",
        "let",
        "match",
        "impl",
        "mod",
        "pub",
        "Err",
        "Ok",
        "Error::Invalid",
        "Error::Backend",
        "format!",
        "write!",
        "println!",
        "rpc_error",
        "shown",
        "\"{x}\"",
        "\"bad {}\"",
        "\"{a} {b}\"",
        "x",
        "a.b",
        "name",
        "e",
        "#[cfg(test)]",
        "#![cfg(test)]",
        "'a",
        "r#\"{}\"#",
        "/* c */",
        "// c\n",
        "\n",
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut bad = Vec::new();
    for _ in 0..20_000 {
        let len = 1 + (next() % 40) as usize;
        let src: String = (0..len)
            .map(|_| WORDS[(next() % WORDS.len() as u64) as usize])
            .collect::<Vec<_>>()
            .join(" ");
        for file in ["gateway/x.rs", "domain/error.rs"] {
            if panics(file, &src) {
                bad.push(format!("{file}: {src}"));
            }
        }
        if bad.len() >= 5 {
            break;
        }
    }
    assert!(bad.is_empty(), "token soups that panic: {bad:#?}");
}

/// #1946: a checkout mounted at /src has a `src` directory in front of the crate's own; the file's name relative to the crate's
/// `src` must still be what the allowlist is keyed by.
#[test]
fn a_checkout_path_with_its_own_src_directory_does_not_change_a_files_name() {
    for root in [
        "/src/proto/klatch",
        "/home/a/src/proto/klatch",
        "/Users/x/klatch/proto/klatch",
        "/src/src/proto/klatch",
    ] {
        let file = format!("{root}/src/gateway/claude_judge.rs");
        assert_eq!(rel_in(root, &file), "gateway/claude_judge.rs", "{file}");
        let nested = format!("{root}/src/domain/src/x.rs");
        assert_eq!(rel_in(root, &nested), "domain/src/x.rs", "{nested}");
    }
    // a planted name that is not under the root keeps the old reading
    assert_eq!(rel_in("/r/klatch", "x/src/gateway/a.rs"), "gateway/a.rs");
    assert_eq!(rel_in("/r/klatch", "gateway/a.rs"), "gateway/a.rs");
}

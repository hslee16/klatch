//! The value expressions `block_values` reads out of a block-like piece (#1927): the last expression of a block is the text
//! after its last `;` at the block's own depth, not after the last `;` anywhere inside it.

use super::lex::{Tok, tokenize};
use super::rules::block_values;

fn values_of(src: &str) -> Vec<Vec<Tok>> {
    block_values(&tokenize(src)).map(<[Tok]>::to_vec).collect()
}

fn expect(src: &str, values: &[&str]) {
    let want: Vec<Vec<Tok>> = values.iter().map(|v| tokenize(v)).collect();
    assert_eq!(values_of(src), want, "{src}");
}

#[test]
fn a_plain_block_gives_the_text_after_its_last_semicolon() {
    expect("{ a; b }", &["b"]);
    expect("{ a; b; c }", &["c"]);
    expect("{ only }", &["only"]);
    expect("unsafe { a; b }", &["b"]);
}

#[test]
fn a_semicolon_inside_a_closure_or_a_block_in_the_value_does_not_split_it() {
    // the value is the whole call; before #1927 it was `"y" })()`, the text after the inner semicolon
    expect(
        "{ x; (|| { let _ = 1; \"y\" })() }",
        &["(|| { let _ = 1; \"y\" })()"],
    );
    expect("{ let a = 1; f(|| { g(); m }) }", &["f(|| { g(); m })"]);
    // a block with a trailing expression after a block that holds a semicolon
    expect("{ x; { y; z } }", &["{ y; z }"]);
}

#[test]
fn a_semicolon_in_the_arguments_of_a_macro_does_not_split_the_value() {
    expect("{ a; vec![1; 3] }", &["vec![1; 3]"]);
    expect("{ a; [0u8; 4] }", &["[0u8; 4]"]);
    expect(
        "{ a; format!(\"{}\", { b; c }) }",
        &["format!(\"{}\", { b; c })"],
    );
}

#[test]
fn each_branch_of_an_if_gives_its_own_value() {
    expect(
        "if c { f(|| { let _ = 1; m }) } else { n }",
        &["f(|| { let _ = 1; m })", "n"],
    );
    expect("if c { a; b } else { d; e }", &["b", "e"]);
}

#[test]
fn a_block_that_ends_in_a_semicolon_has_an_empty_value() {
    // `{ a; }` is `()`: the text after its last semicolon is nothing, as before
    assert!(values_of("{ a; }").iter().all(Vec::is_empty));
}

#[test]
fn a_match_still_gives_the_value_of_each_arm() {
    expect("match x { p => a, q => { s; t } }", &["a", "{ s; t }"]);
}

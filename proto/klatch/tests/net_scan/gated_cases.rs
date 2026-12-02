//! The self-test cases of `gated` (#1862): whether a `TcpStream` after a `#[cfg(test)]` is read as test code. A
//! `#[cfg(test)]` on something that is not an item (a match arm, a field, a parameter, a variant, a closure parameter)
//! must leave the code after it shipped; a real test item, a test `let` and a test block statement stay test code.
//! `check_item_cases` runs them.

use super::gated::in_test_item;
use super::lex::{Kind, tokenize};

/// `(what, source, inside a #[cfg(test)] item)`: whether the one `TcpStream` of the source is read as test code.
pub const IN_TEST_CASES: &[(&str, &str, bool)] = &[
    // #1907: a macro that matches `$(#[$m:meta])*` and drops the attribute emits the code it wraps, so what stands in a macro
    // call's token tree is read as shipped
    (
        "#1907 a function after a test attribute in a macro call",
        "m! { #[cfg(test)] fn t() { TcpStream::connect(a); } }",
        false,
    ),
    (
        "#1907 a statement after a test attribute in a macro call",
        "fn f() { m!(#[cfg(test)] TcpStream::connect(a);); }",
        false,
    ),
    (
        "#1907 a match arm after a test attribute in a macro call",
        "m! { match x { #[cfg(test)] 0 => TcpStream::connect(a), _ => () } }",
        false,
    ),
    (
        "#1907 a test function beside the macro call is still test code",
        "m! { x }\n#[cfg(test)]\nfn t() { TcpStream::connect(a); }",
        true,
    ),
    (
        "#1907 a test function after a call in a function is still test code",
        "fn f() { m!(1); }\n#[cfg(test)]\nfn t() { TcpStream::connect(a); }",
        true,
    ),
    (
        "#1862 a connect after a test match arm",
        "fn f(x: u8) { match x { #[cfg(test)] 0 => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect after a test struct expression field",
        "fn f() { S { #[cfg(test)] a: 1, b: TcpStream::connect(a) }; }",
        false,
    ),
    (
        "#1862 a connect after a test parameter",
        "fn f(#[cfg(test)] a: u8) { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1862 a connect after a test enum variant",
        "enum E { #[cfg(test)] A, B }\nfn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1862 a connect after a test closure parameter",
        "fn f() { g(|#[cfg(test)] a: u8| a) }\nfn h() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1862 a connect after a test arm named union",
        "fn f() { match y { #[cfg(test)] union => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect after a test struct field of a definition",
        "struct S { #[cfg(test)] a: u8 }\nfn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1862 a connect after a test statement macro without a ;",
        "fn f() { #[cfg(test)] m!(a) }\nfn h() { TcpStream::connect(a); }",
        false,
    ),
    (
        "cfg(not(test))",
        "#[cfg(not(test))] fn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "cfg(all(test, ..))",
        "#[cfg(all(test, unix))] fn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "cfg(any(test, ..))",
        "#[cfg(any(test, unix))] fn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "cfg_attr(test, ..)",
        "#[cfg_attr(test, allow(x))] fn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "an inner cfg(test)",
        "#![cfg(test)]\nfn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "a test module",
        "#[cfg(test)] mod tests { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a pub(crate) test module",
        "#[cfg(test)]\npub(crate) mod t { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test fn",
        "#[cfg(test)] #[test] fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test pub async fn",
        "#[cfg(test)] pub async fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test const fn",
        "#[cfg(test)] const fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test const unsafe fn",
        "#[cfg(test)] const unsafe fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test async unsafe fn",
        "#[cfg(test)] async unsafe fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test unsafe fn",
        "#[cfg(test)] unsafe fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test safe fn",
        "#[cfg(test)] safe fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test default fn",
        "#[cfg(test)] default fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test extern fn",
        "#[cfg(test)] extern \"C\" fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test extern fn without an abi",
        "#[cfg(test)] extern fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test extern block",
        "#[cfg(test)] extern \"C\" { fn f(x: [u8; TcpStream]); }",
        true,
    ),
    (
        "a test impl",
        "#[cfg(test)] impl X { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test unsafe impl",
        "#[cfg(test)] unsafe impl X for Y { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test default impl",
        "#[cfg(test)] default impl X for Y { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test trait",
        "#[cfg(test)] trait T { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test unsafe trait",
        "#[cfg(test)] unsafe trait T { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test auto trait",
        "#[cfg(test)] auto trait T { fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test const",
        "#[cfg(test)] const C: () = { TcpStream::connect(a); };",
        true,
    ),
    (
        "a test unnamed const",
        "#[cfg(test)] const _: () = { TcpStream::connect(a); };",
        true,
    ),
    (
        "a test static",
        "#[cfg(test)] static S: u8 = g(TcpStream::connect(a));",
        true,
    ),
    (
        "a test struct",
        "#[cfg(test)] struct S([u8; TcpStream]);",
        true,
    ),
    ("a test enum", "#[cfg(test)] enum E { A = TcpStream }", true),
    (
        "a test union",
        "#[cfg(test)] union U { a: [u8; TcpStream] }",
        true,
    ),
    (
        "a test generic union",
        "#[cfg(test)] union U<T> { a: [T; TcpStream] }",
        true,
    ),
    ("a test type", "#[cfg(test)] type T = TcpStream;", true),
    ("a test use", "#[cfg(test)] use std::net::TcpStream;", true),
    (
        "a test extern crate",
        "#[cfg(test)] extern crate TcpStream;",
        true,
    ),
    (
        "a test mod declaration",
        "#[cfg(test)] mod TcpStream;",
        true,
    ),
    (
        "a test macro_rules",
        "#[cfg(test)] macro_rules! m { () => { TcpStream::connect(a) } }",
        true,
    ),
    (
        "a test macro 2.0",
        "#[cfg(test)] macro m() { TcpStream::connect(a) }",
        true,
    ),
    (
        "a test macro call",
        "#[cfg(test)] m!(TcpStream::connect(a));",
        true,
    ),
    (
        "a test macro call in brackets",
        "#[cfg(test)] m![TcpStream::connect(a)];",
        true,
    ),
    (
        "a test let",
        "fn f() { #[cfg(test)] let s = TcpStream::connect(a); }",
        true,
    ),
    (
        "#1862 a connect in a block after a test field named union",
        "fn f() { S { #[cfg(test)] union: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1862 a connect in the arm after a test arm named union with a guard",
        "fn f() { match y { #[cfg(test)] union if c => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect in a block after a test field named raw",
        "fn f() { S { #[cfg(test)] raw: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1862 a connect in the arm after a test arm named macro_rules",
        "fn f() { match y { #[cfg(test)] macro_rules => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect in the arm after a test arm named default",
        "fn f() { match y { #[cfg(test)] default => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect in the arm after a test arm named auto",
        "fn f() { match y { #[cfg(test)] auto => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect in the arm after a test arm named safe",
        "fn f() { match y { #[cfg(test)] safe => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect in the arm after a test arm whose pattern is a macro in parentheses",
        "fn f() { match y { #[cfg(test)] m!(a) => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1862 a connect after a test async move closure",
        "fn f() { call(#[cfg(test)] async move || a, || { TcpStream::connect(a) }) }",
        false,
    ),
    (
        "#1862 a connect before the closer that ends a test item early",
        "fn f() { call(#[cfg(test)] const X, TcpStream::connect(a)) }",
        false,
    ),
    (
        "#1862 a connect after a test block",
        "fn f() { #[cfg(test)] { g() } }\nfn h() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1862 a connect after a test if",
        "fn f() { #[cfg(test)] if a { g() } }\nfn h() { TcpStream::connect(a); }",
        false,
    ),
    (
        "a test fn after a test field is still test code",
        "struct S { #[cfg(test)] a: u8 }\n#[cfg(test)] fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "a test if",
        "fn f() { #[cfg(test)] if a > 0 { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test match",
        "fn f() { #[cfg(test)] match a { _ => TcpStream::connect(a) } }",
        true,
    ),
    (
        "a test loop",
        "fn f() { #[cfg(test)] loop { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test while",
        "fn f() { #[cfg(test)] while a { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test for",
        "fn f() { #[cfg(test)] for a in b { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test unsafe block",
        "fn f() { #[cfg(test)] unsafe { TcpStream::connect(a); } }",
        true,
    ),
    (
        "a test block",
        "fn f() { #[cfg(test)] { TcpStream::connect(a); } }",
        true,
    ),
    (
        "#1896 a connect after a test match arm named r#let",
        "fn f(x: u8) { match x { #[cfg(test)] r#let => r#let, _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#let",
        "fn f() { S { #[cfg(test)] r#let: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#fn",
        "fn f() { S { #[cfg(test)] r#fn: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#mod",
        "fn f() { S { #[cfg(test)] r#mod: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#use",
        "fn f() { S { #[cfg(test)] r#use: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#impl",
        "fn f() { S { #[cfg(test)] r#impl: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#struct",
        "fn f() { S { #[cfg(test)] r#struct: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#enum",
        "fn f() { S { #[cfg(test)] r#enum: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#trait",
        "fn f() { S { #[cfg(test)] r#trait: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#type",
        "fn f() { S { #[cfg(test)] r#type: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#static",
        "fn f() { S { #[cfg(test)] r#static: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#if",
        "fn f() { S { #[cfg(test)] r#if: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#match",
        "fn f() { S { #[cfg(test)] r#match: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#loop",
        "fn f() { S { #[cfg(test)] r#loop: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#while",
        "fn f() { S { #[cfg(test)] r#while: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#for",
        "fn f() { S { #[cfg(test)] r#for: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#const",
        "fn f() { S { #[cfg(test)] r#const: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#unsafe",
        "fn f() { S { #[cfg(test)] r#unsafe: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#async",
        "fn f() { S { #[cfg(test)] r#async: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#extern",
        "fn f() { S { #[cfg(test)] r#extern: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test struct field named r#pub",
        "fn f() { S { #[cfg(test)] r#pub: 1, b: { TcpStream::connect(a) } }; }",
        false,
    ),
    (
        "#1896 a connect after a test closure parameter named r#fn",
        "fn f() { g(|#[cfg(test)] r#fn: u8| { TcpStream::connect(a); }); }",
        false,
    ),
    (
        "#1896 a connect after a test arm named r#extern",
        "fn f(x: u8) { match x { #[cfg(test)] r#extern => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1896 a connect after a test arm named r#unsafe",
        "fn f(x: u8) { match x { #[cfg(test)] r#unsafe => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1896 a connect after a test arm named r#async",
        "fn f(x: u8) { match x { #[cfg(test)] r#async => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1896 a connect after a test arm named r#pub",
        "fn f(x: u8) { match x { #[cfg(test)] r#pub => (), _ => { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1896 a connect in a fn after a test const generic parameter",
        "fn run<#[cfg(test)] const N: usize>() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1896 a connect in an impl after a test const generic parameter",
        "impl<#[cfg(test)] const N: usize> X { fn f() { TcpStream::connect(a); } }",
        false,
    ),
    (
        "#1896 a connect after a second test const generic parameter",
        "fn run<A, #[cfg(test)] const N: usize>() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1896 a connect after a test const generic parameter with another attribute",
        "fn run<#[a] #[cfg(test)] const N: usize>() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1896 a connect after a test const generic parameter with a default",
        "struct S<#[cfg(test)] const N: usize = 1>(u8);
fn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "a test const item after a semicolon",
        "fn f() { g(); #[cfg(test)] const X: u8 = g(TcpStream::connect(a)); }",
        true,
    ),
    (
        "a test const item in an impl",
        "impl X { #[cfg(test)] const X: u8 = g(TcpStream::connect(a)); }",
        true,
    ),
    (
        "#1897 a const that is not an item or a block is not read as one",
        "macro_rules! m { ($x:ident) => { call(#[cfg(test)] const $x, { TcpStream::connect(a) }) } }",
        false,
    ),
    (
        "#1897 a test const block",
        "fn f() { #[cfg(test)] const { TcpStream::connect(a); }; }",
        true,
    ),
    (
        "#1897 a test expression statement",
        "fn f() { #[cfg(test)] TcpStream::connect(a).ok(); }",
        true,
    ),
    (
        "#1897 a test expression statement after a block",
        "fn f() { if c { g() } #[cfg(test)] TcpStream::connect(a).ok(); }",
        true,
    ),
    (
        "#1897 a test expression statement after a semicolon",
        "fn f() { g(); #[cfg(test)] TcpStream::connect(a).ok(); h(); }",
        true,
    ),
    (
        "#1897 the statement after a test expression statement",
        "fn f() { #[cfg(test)] g(); TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 a closure parameter is not a statement",
        "fn f() { |#[cfg(test)] a: u8| TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 a test closure parameter in a statement",
        "fn f() { { |#[cfg(test)] a: u8| TcpStream::connect(a); } }",
        false,
    ),
    (
        "#1897 a struct field is not a statement",
        "fn f() { S { #[cfg(test)] a: 1, b: x }; TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 a generic parameter is not a statement",
        "fn f<#[cfg(test)] T: Tr>() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 a second generic parameter is not an arm",
        "fn f<A, #[cfg(test)] T: Tr>(x: u8) -> u8 { match x { _ => TcpStream::connect(a) } }",
        false,
    ),
    (
        "#1897 a test expression statement ends before a block",
        "fn f() { #[cfg(test)] S { a: 1 }.run(); TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 a test match arm with a block",
        "fn f(x: u8) { match x { #[cfg(test)] 0 => { TcpStream::connect(a); } _ => () } }",
        true,
    ),
    (
        "#1897 a test match arm with an expression",
        "fn f(x: u8) { match x { #[cfg(test)] 0 => TcpStream::connect(a), _ => () } }",
        true,
    ),
    (
        "#1897 a test match arm with a guard",
        "fn f(x: u8) { match x { #[cfg(test)] y if y == 1 => TcpStream::connect(a), _ => () } }",
        true,
    ),
    (
        "#1897 the arm after a test arm",
        "fn f(x: u8) { match x { #[cfg(test)] 0 => g(), _ => TcpStream::connect(a) } }",
        false,
    ),
    (
        "#1897 the arm after a test block arm",
        "fn f(x: u8) { match x { #[cfg(test)] 0 => { g() } _ => TcpStream::connect(a) } }",
        false,
    ),
    (
        "#1897 the last arm after a test arm in a nested call",
        "fn f(x: u8) { match x { #[cfg(test)] 0 => g(h(1, 2)), _ => TcpStream::connect(a) } }",
        false,
    ),
    (
        "#1897 a test arm after another arm",
        "fn f(x: u8) { match x { 1 => (), #[cfg(test)] 0 => TcpStream::connect(a), _ => () } }",
        true,
    ),
    (
        "#1897 a test async block",
        "fn f() { #[cfg(test)] async { TcpStream::connect(a); }; }",
        true,
    ),
    (
        "#1897 a test async move block",
        "fn f() { #[cfg(test)] async move { TcpStream::connect(a); }; }",
        true,
    ),
    (
        "#1897 a test async closure is still not a block",
        "fn f() { call(#[cfg(test)] async move || a, TcpStream::connect(a)) }",
        false,
    ),
    (
        "#1897 a test labelled block",
        "fn f() { #[cfg(test)] 'a: { TcpStream::connect(a); } }",
        true,
    ),
    (
        "#1897 a test labelled loop",
        "fn f() { #[cfg(test)] 'a: loop { TcpStream::connect(a); } }",
        true,
    ),
    (
        "#1897 a lifetime parameter bound is not a labelled block",
        "fn f<#[cfg(test)] 'a: 'b>() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 a test macro call with a leading path separator",
        "fn f() { #[cfg(test)] ::a::m!{ TcpStream::connect(a) } }",
        true,
    ),
    (
        "#1897 the else of a test if",
        "fn f() { #[cfg(test)] if a { g() } else { TcpStream::connect(a); } }",
        true,
    ),
    (
        "#1897 the else if of a test if",
        "fn f() { #[cfg(test)] if a { g() } else if b { h() } else { TcpStream::connect(a); } }",
        true,
    ),
    (
        "#1897 the code after a test if else",
        "fn f() { #[cfg(test)] if a { g() } else { h() } TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 an else on a test let is not an if",
        "fn f() { #[cfg(test)] let Some(a) = b else { return }; TcpStream::connect(a); }",
        false,
    ),
    (
        "#1897 a #[test] alone is not a cfg(test)",
        "#[test] fn f() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in if without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { 1 } else { 2 } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in if else if without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { 1 } else if x < 0 { 2 } else { 3 } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in match without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => match x { _ => 1 } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in unsafe without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => unsafe { 1 } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in loop without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => loop { break 1; } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in while without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => while false { } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in for without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => for _ in 0..1 { } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in const without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => const { 1 } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in labelled block without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => 'a: { break 'a 1; } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in labelled loop without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => 'a: loop { break 'a 1; } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in block without a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => { 1 } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in if, in the middle of a match",
        "fn f(x: i32) -> i32 { match x { 0 => 0, #[cfg(test)] 1 => if x > 0 { 1 } else { 2 } 2 => { TcpStream::connect(a); 3 } _ => 4 } }",
        false,
    ),
    (
        "#1904 the arm after a test arm ending in else if",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { 1 } else if x < 0 { 2 } else { 3 } _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 a test arm whose if body connects",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { TcpStream::connect(a) } else { 2 } _ => 3 } }",
        true,
    ),
    (
        "#1904 a test arm whose else connects",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { 1 } else { TcpStream::connect(a) } _ => 3 } }",
        true,
    ),
    (
        "#1904 a test arm whose else if connects",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { 1 } else if x < 0 { TcpStream::connect(a) } else { 3 } _ => 3 } }",
        true,
    ),
    (
        "#1904 a test arm whose match body connects",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => match x { _ => TcpStream::connect(a) } _ => 3 } }",
        true,
    ),
    (
        "#1904 a test arm whose labelled block connects",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => 'a: { TcpStream::connect(a); } _ => 3 } }",
        true,
    ),
    (
        "#1904 a test arm whose unsafe block connects",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => unsafe { TcpStream::connect(a) } _ => 3 } }",
        true,
    ),
    (
        "#1904 a test arm whose if body has a comma after it",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { 1 } else { TcpStream::connect(a) }, _ => 3 } }",
        true,
    ),
    (
        "#1904 the arm after a test arm ending in if and a comma",
        "fn f(x: i32) -> i32 { match x { #[cfg(test)] 1 => if x > 0 { 1 } else { 2 }, _ => { TcpStream::connect(a); 3 } } }",
        false,
    ),
    (
        "#1904 a statement does not start after a comma",
        "fn f() { m!{ a, #[cfg(test)] TcpStream::connect(a); b } }",
        false,
    ),
    (
        "#1904 a generic parameter list ends the scan for an arrow",
        "fn f<A, #[cfg(test)] T: Tr>() {}
x => { TcpStream::connect(a) }",
        false,
    ),
    (
        "#1904 an arm with an empty body gates nothing",
        "fn f(x: u8) { match x { #[cfg(test)] TcpStream => , _ => () } }",
        false,
    ),
    (
        "#1904 an arrow stops the statement reading",
        "fn f() { #[cfg(test)] a > b => TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 a block stops the statement reading",
        "fn f() { #[cfg(test)] S { f: { TcpStream::connect(a); 1 } }.run(); }",
        false,
    ),
    (
        "#1904 a struct pattern in a test arm",
        "fn f(x: u8) { match x { #[cfg(test)] S { a } => TcpStream::connect(a), _ => () } }",
        true,
    ),
    (
        "#1904 an else on a raw identifier is not an else",
        "fn f() { #[cfg(test)] if a { g() } r#else { x: TcpStream::connect(a) }; }",
        false,
    ),
    (
        "#1904 an else if with no block gates nothing",
        "fn f() { #[cfg(test)] if a { g() } else if TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 an auto before a raw trait is not an item",
        "fn f() { call(#[cfg(test)] auto r#trait, { TcpStream::connect(a) }) }",
        false,
    ),
    (
        "#1904 a raw pub is not a visibility",
        "fn f() { call(#[cfg(test)] r#pub struct, { TcpStream::connect(a) }) }",
        false,
    ),
    (
        "#1904 an inner attribute before a test statement",
        "fn f() { #![allow(x)] #[cfg(test)] TcpStream::connect(a).ok(); }",
        true,
    ),
    (
        "#1904 a raw word after a qualifier is not an item word",
        "fn f() { call(#[cfg(test)] unsafe r#impl!{ TcpStream::connect(a) }, 1) }",
        false,
    ),
    (
        "#1904 a raw where after a union name is not a where clause",
        "fn f() { call(#[cfg(test)] union u r#where, { TcpStream::connect(a) }) }",
        false,
    ),
    (
        "#1904 a statement after a test macro repetition is shipped",
        "macro_rules! mk { ($($e:expr),*) => { fn f() { #[cfg(test)] $( drop($e); )* TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 the arm after a test macro repetition is shipped",
        "macro_rules! mk { ($($v:pat => $n:expr),*) => { fn g(x: i32) -> i32 { match x { #[cfg(test)] $( $v => $n, )* _ => { TcpStream::connect(a) } } } } }",
        false,
    ),
    (
        "#1904 a test statement of one metavariable (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! mk { ($e:expr) => { fn h() { #[cfg(test)] drop($e, TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 a test arm of a metavariable pattern (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! mk { ($p:pat) => { fn i(x: i32) -> i32 { match x { #[cfg(test)] $p => TcpStream::connect(a), _ => 2 } } } }",
        false,
    ),
    (
        "#1904 a test statement that starts with a metavariable (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! mk { ($e:expr) => { fn h() { #[cfg(test)] $e.run(TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 a test statement that starts with a parenthesis",
        "fn f() { #[cfg(test)] (TcpStream::connect(a)).ok(); }",
        true,
    ),
    (
        "#1904 the statement after a test metavariable (block) with no semicolon",
        "macro_rules! m { ($block:block) => { fn f() { #[cfg(test)] $block TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 the statement after a test metavariable (stmt) with no semicolon",
        "macro_rules! m { ($stmt:stmt) => { fn f() { #[cfg(test)] $stmt TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 the statement after a test metavariable (item) with no semicolon",
        "macro_rules! m { ($item:item) => { fn f() { #[cfg(test)] $item TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 the statement after a test metavariable (expr) with no semicolon",
        "macro_rules! m { ($expr:expr) => { fn f() { #[cfg(test)] $expr TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 the statement after a test metavariable (tt) with no semicolon",
        "macro_rules! m { ($tt:tt) => { fn f() { #[cfg(test)] $tt TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm of a block metavariable with no comma",
        "macro_rules! m { ($b:block) => { fn f(x: u8) { match x { #[cfg(test)] 1 => $b _ => { TcpStream::connect(a) } } } } }",
        false,
    ),
    (
        "#1904 the arm after a test arm of an expr metavariable with no comma",
        "macro_rules! m { ($b:expr) => { fn f(x: u8) { match x { #[cfg(test)] 1 => $b _ => { TcpStream::connect(a) } } } } }",
        false,
    ),
    (
        "#1904 the arms after a test arm and a repetition with a separator",
        "macro_rules! m { ($($p:literal => $e:expr),*) => { fn f(x: u8) { match x { #[cfg(test)] 0 => () $( , $p => { let _ = $e; TcpStream::connect(a) } )* , _ => {} } } } }",
        false,
    ),
    (
        "#1904 the statements after a test statement and a repetition with a separator",
        "macro_rules! m { ($($e:expr),*) => { fn f() { #[cfg(test)] drop(1) $( ; drop(TcpStream::connect(a)) )* ; } } }",
        false,
    ),
    (
        "#1904 the statements after a test let and a repetition with a separator",
        "macro_rules! m { ($($e:expr),*) => { fn f() { #[cfg(test)] let _a = 1 $( ; let _b = TcpStream::connect(a) )* ; } } }",
        false,
    ),
    (
        "#1904 the statement after a test item metavariable followed by a call",
        "macro_rules! m { ($b:block) => { fn f() { #[cfg(test)] $b (TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 the statement after a test metavariable and a minus",
        "macro_rules! m { ($b:block) => { fn f() { #[cfg(test)] $b -TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 a test statement of a metavariable and a semicolon",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] $e; } } }
fn g() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 a test statement of a metavariable then a connect after its semicolon",
        "macro_rules! m { ($n:expr) => { fn f() { #[cfg(test)] $n; TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 a test statement with a crate path (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] $crate::g($e, TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 a test statement of a metavariable method call (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] $e.run(TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 a test statement with an operator after a metavariable (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] $e + TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 a test statement of a metavariable path (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:ident) => { fn f() { #[cfg(test)] $e::run(TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 a test arm of metavariables (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($p:pat, $n:expr) => { fn f(x: u8) { match x { #[cfg(test)] $p => $n.run(TcpStream::connect(a)), _ => () } } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable inside a call (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] drop($e, TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 a test arm with a metavariable and a call (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f(x: u8) { match x { #[cfg(test)] 0 => g($e, TcpStream::connect(a)), _ => () } } } }",
        false,
    ),
    (
        "#1904 a test arm of a metavariable body then a comma (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f(x: u8) { match x { #[cfg(test)] 0 => TcpStream::connect(a).run($e), _ => () } } } }",
        false,
    ),
    (
        "#1904 a test fn named by a metavariable (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($n:ident) => { #[cfg(test)] fn $n() { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 a test fn after a metavariable visibility is not read as an item (fail safe, as before)",
        "macro_rules! m { ($v:vis) => { #[cfg(test)] $v fn f() { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 a lone dollar is not a metavariable (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "fn f() { #[cfg(test)] TcpStream::connect(a) == $ + 1; }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before ; (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) == $e; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before . (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) == $e.x; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before ? (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) == $e?; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before : (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) == $e::x; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before + (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) + $e + 1; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before / (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) / $e / 1; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before % (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) % $e % 1; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before ^ (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) ^ $e ^ 1; } } }",
        false,
    ),
    (
        "#1904 a test statement with a metavariable before > (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f() { #[cfg(test)] TcpStream::connect(a) == $e > 1; } } }",
        false,
    ),
    (
        "#1904 a test arm with a metavariable before a comma (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f(x: u8) { match x { #[cfg(test)] 0 => TcpStream::connect(a) + $e, _ => () } } } }",
        false,
    ),
    (
        "#1904 a test arm with a metavariable before a brace (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:expr) => { fn f(x: u8) { match x { #[cfg(test)] 0 => TcpStream::connect(a) + $e } } } }",
        false,
    ),
    (
        "#1904 a test arm pattern with a metavariable before an arrow (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($e:pat) => { fn f(x: u8) { match x { #[cfg(test)] TcpStream | $e => 1, _ => () } } } }",
        false,
    ),
    (
        "#1904 a test arm pattern with a metavariable before an at sign (inside a macro_rules body or after a dollar: read as shipped, fail safe)",
        "macro_rules! m { ($i:ident) => { fn f(x: u8) { match x { #[cfg(test)] TcpStream | $i @ 1 => 1, _ => () } } } }",
        false,
    ),
    (
        "#1904 the next arm after a while arm built on a metavariable",
        "macro_rules! m { ($b:block) => { fn f(x: u8) { match x { #[cfg(test)] 1 => while false $b 2 => TcpStream::connect(a), _ => {} } } } }",
        false,
    ),
    (
        "#1904 the next arm after a loop arm built on a metavariable",
        "macro_rules! m { ($b:block) => { fn f(x: u8) { match x { #[cfg(test)] 1 => loop $b 2 => TcpStream::connect(a), _ => {} } } } }",
        false,
    ),
    (
        "#1904 the next arm after an if arm built on metavariables",
        "macro_rules! m { ($b:block) => { fn f(x: u8) { match x { #[cfg(test)] 1 => if true $b else $b 2 => TcpStream::connect(a), _ => {} } } } }",
        false,
    ),
    (
        "#1904 the statement after a test metavariable and a path",
        "macro_rules! m { ($b:block) => { fn f() { #[cfg(test)] $b ::std::mem::drop(TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 the statement after a test metavariable and a range",
        "macro_rules! m { ($b:block) => { fn f() { #[cfg(test)] $b ..drop(TcpStream::connect(a)); } } }",
        false,
    ),
    (
        "#1904 the fn after a test fn whose body is a metavariable",
        "macro_rules! m { ($b:block) => { #[cfg(test)] fn helper() $b } }
fn shipped() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 the fn after a test fn whose body is a metavariable (outside a macro body)",
        "#[cfg(test)] fn helper() $b
fn shipped() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 the fn after a test fn with a metavariable return type and body",
        "#[cfg(test)] fn helper() -> $t $b
fn shipped() { TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 the fn after a test method whose body is a metavariable",
        "impl X { #[cfg(test)] fn helper() $b
fn shipped() { TcpStream::connect(a); } }",
        false,
    ),
    (
        "#1904 the statement after a test loop on a metavariable",
        "fn f() { #[cfg(test)] loop $b TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 the statement after a test if on a metavariable",
        "fn f() { #[cfg(test)] if true $b TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 the statement after a test while on a metavariable",
        "fn f() { #[cfg(test)] while false $b TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 a dollar stops the statement reading",
        "fn f() { #[cfg(test)] $b TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 a dollar stops the arm pattern reading",
        "fn f(x: u8) { match x { #[cfg(test)] $p => { TcpStream::connect(a) } _ => () } }",
        false,
    ),
    (
        "#1904 a dollar stops the arm body reading",
        "fn f(x: u8) { match x { #[cfg(test)] 1 => $b 2 => TcpStream::connect(a), _ => () } }",
        false,
    ),
    (
        "#1904 a dollar stops the let reading",
        "fn f() { #[cfg(test)] let _a = 1 $b TcpStream::connect(a); }",
        false,
    ),
    (
        "#1904 a dollar stops the block-like arm body reading",
        "fn f(x: u8) { match x { #[cfg(test)] 1 => if true $b else $b 2 => TcpStream::connect(a), _ => () } }",
        false,
    ),
    (
        "#1904 a test macro_rules definition with metavariables",
        "#[cfg(test)] macro_rules! m { ($e:expr) => { TcpStream::connect(a).run($e) } }",
        true,
    ),
    (
        "#1904 a test mod holding a macro_rules definition with metavariables",
        "#[cfg(test)] mod t { macro_rules! m { ($e:expr) => { $e } } fn f() { TcpStream::connect(a); } }",
        true,
    ),
    (
        "#1904 a test fn after a macro_rules definition with metavariables",
        "macro_rules! m { ($e:expr) => { $e } }
#[cfg(test)] fn f() { TcpStream::connect(a); }",
        true,
    ),
    (
        "#1904 a test attribute in a nested macro_rules body",
        "macro_rules! m { () => { macro_rules! n { ($e:expr) => { #[cfg(test)] fn g() { TcpStream::connect(a); } } } } }",
        false,
    ),
    (
        "#1904 a test attribute in a macro_rules body written with parentheses",
        "macro_rules! m ( ($e:expr) => { #[cfg(test)] fn g() { TcpStream::connect(a); } } );",
        false,
    ),
    (
        "#1904 a test attribute in a macro_rules body even without a metavariable",
        "macro_rules! m { () => { #[cfg(test)] fn g() { TcpStream::connect(a); } } }",
        false,
    ),
    (
        "#1904 a test attribute after a macro_rules body is read again",
        "macro_rules! m { () => { } }
#[cfg(test)] fn g() { TcpStream::connect(a); }",
        true,
    ),
    (
        "#1904 a test attribute before a macro_rules body is read again",
        "#[cfg(test)] fn g() { TcpStream::connect(a); }
macro_rules! m { () => { } }",
        true,
    ),
    (
        "#1904 a variable named macro_rules is not a macro definition",
        "fn f(v: Vec<u8>) { for macro_rules in v { #[cfg(test)] fn g() { TcpStream::connect(a); } } }",
        true,
    ),
    (
        "#1904 a raw macro_rules is not a macro definition",
        "r#macro_rules ! m { #[cfg(test)] fn g() { TcpStream::connect(a); } }",
        true,
    ),
];

/// `(what, source, token index, inside a #[cfg(test)] item)`: the reading of a token that is not an identifier, which
/// pins where a gated item ends (the `;` or `}` that closes it is inside it, the token after it is not; #1897).
pub const IN_TEST_END_CASES: &[(&str, &str, usize, bool)] = &[
    (
        "the closing brace of a test fn",
        "#[cfg(test)] fn f() {}",
        12,
        true,
    ),
    (
        "the token after a test fn",
        "#[cfg(test)] fn f() {} x",
        13,
        false,
    ),
    (
        "the semicolon of a test use",
        "#[cfg(test)] use a;",
        9,
        true,
    ),
    (
        "the token after a test use",
        "#[cfg(test)] use a; x",
        10,
        false,
    ),
    (
        "the attribute of a test fn",
        "x #[cfg(test)] fn f() {}",
        1,
        true,
    ),
    (
        "the token before a test attribute",
        "x #[cfg(test)] fn f() {}",
        0,
        false,
    ),
];

/// The cases of `IN_TEST_CASES` whose reading is not the one wanted, each as `what: source`.
pub fn wrong_in_test_flags() -> Vec<String> {
    let mut wrong = Vec::new();
    for (what, src, in_test) in IN_TEST_CASES {
        let t = tokenize(src);
        let at: Vec<usize> = (0..t.len())
            .filter(|&k| t[k].kind == Kind::Id("TcpStream".to_string()))
            .collect();
        assert_eq!(at.len(), 1, "{what}: one TcpStream in {src}");
        if in_test_item(&t, at[0]) != *in_test {
            wrong.push(format!("{what}: {src}"));
        }
    }
    for (what, src, k, in_test) in IN_TEST_END_CASES {
        let t = tokenize(src);
        if in_test_item(&t, *k) != *in_test {
            wrong.push(format!("{what}: {src}"));
        }
    }
    wrong
}

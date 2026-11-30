//! The self-test cases of `gated` (#1862): whether a `TcpStream` after a `#[cfg(test)]` is read as test code. A
//! `#[cfg(test)]` on something that is not an item (a match arm, a field, a parameter, a variant, a closure parameter)
//! must leave the code after it shipped; a real test item, a test `let` and a test block statement stay test code.
//! `check_item_cases` runs them.

use super::gated::in_test_item;
use super::lex::{Kind, tokenize};

/// `(what, source, inside a #[cfg(test)] item)`: whether the one `TcpStream` of the source is read as test code.
pub const IN_TEST_CASES: &[(&str, &str, bool)] = &[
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
    wrong
}

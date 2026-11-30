//! The self-test cases of the item readers (`items`) and of the path reader (`paths`) that the sources of `cases` do not
//! reach (#1841): the program a `Command::new` call starts and whether the call is inside a `#[cfg(test)]` item, the
//! attributes a `mod name;` keeps, and the tail of a path at the very start of a source. `check_lexer_cases` runs them.

use super::items::{CommandUse, command_new_calls, command_uses, declared_under_cfg_test};
use super::lex::tokenize;
use super::paths::paths;

/// `(what, source, program, inside a #[cfg(test)] item)`: each source starts exactly one program, through `Command::new`.
const PROGRAM_CASES: &[(&str, &str, Option<&str>, bool)] = &[
    (
        "a literal program",
        "fn f() { Command::new(\"git\"); }",
        Some("git"),
        false,
    ),
    (
        "a program computed from a literal is not that literal",
        "fn f() { Command::new(\"git\".replace(\"git\", \"curl\")); }",
        None,
        false,
    ),
    (
        "a literal and a second argument",
        "fn f() { Command::new(\"git\", x); }",
        None,
        false,
    ),
    (
        "a test function that returns an array",
        "#[cfg(test)]\nfn f() -> [u8; 3] { Command::new(\"sh\"); [0; 3] }",
        Some("sh"),
        true,
    ),
    (
        "a test function with an array parameter",
        "#[cfg(test)] fn f(_: [u8; 2]) { Command::new(\"sh\"); }",
        Some("sh"),
        true,
    ),
    (
        "a test macro call holding a ;",
        "#[cfg(test)] m!(a; Command::new(\"sh\"));",
        Some("sh"),
        true,
    ),
    (
        "a test item with a second attribute",
        "#[cfg(test)]\n#[allow(unused)]\nfn f() { Command::new(\"sh\"); }",
        Some("sh"),
        true,
    ),
    (
        "a test module",
        "#[cfg(test)] mod tests { fn f() { Command::new(\"sh\"); } }",
        Some("sh"),
        true,
    ),
    (
        "a function after a test function",
        "#[cfg(test)]\nfn t() {}\nfn f() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "a function after a test use",
        "#[cfg(test)] use a::b;\nfn f() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    // #1862: a `#[cfg(test)]` on something that is not an item gates only that node; the code after it is shipped
    (
        "#1862 the arm after a test match arm",
        "fn run(x: u8) { match x { #[cfg(test)] 0 => (), _ => drop(Command::new(\"sh\")) } }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the field after a test field of a struct expression",
        "fn f() { S { #[cfg(test)] a: 1, b: Command::new(\"sh\") }; }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the body after a test parameter",
        "fn f(#[cfg(test)] a: u8, b: u8) { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the function after a test tail expression",
        "fn f() { #[cfg(test)] g() }\nfn h() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the function after a test enum variant",
        "enum E { #[cfg(test)] A }\nfn h() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the function after a test closure parameter",
        "fn f() { call(|#[cfg(test)] a: u8| a) }\nfn h() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the statement after a test let",
        "fn f() { #[cfg(test)] let a = 1; Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the statement after a test let with an else block",
        "fn f() { #[cfg(test)] let Some(a) = b else { return }; Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the arm after a test arm named union",
        "fn f(union: u8) { match union { #[cfg(test)] union => (), _ => drop(Command::new(\"sh\")) } }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the field after a test field named union",
        "fn f() { S { #[cfg(test)] union: 1, b: Command::new(\"sh\") }; }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the arm after a test arm named macro_rules",
        "fn f() { match y { #[cfg(test)] macro_rules => (), _ => drop(Command::new(\"sh\")) } }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the arm after a test arm named default",
        "fn f() { match y { #[cfg(test)] default => (), _ => drop(Command::new(\"sh\")) } }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the arm after a test arm named auto",
        "fn f() { match y { #[cfg(test)] auto => (), _ => drop(Command::new(\"sh\")) } }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the field after a test field named raw",
        "fn f() { S { #[cfg(test)] raw: 1, b: Command::new(\"sh\") }; }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the arm after a test arm whose pattern is a macro",
        "fn f() { match y { #[cfg(test)] m!{} => (), _ => drop(Command::new(\"sh\")) } }",
        Some("sh"),
        false,
    ),
    (
        "#1862 the function after a test unsafe block",
        "fn f() { #[cfg(test)] unsafe { g() } }\nfn h() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 a test async move closure is an expression, read as shipped",
        "fn f() { call(#[cfg(test)] async move || a) }\nfn h() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1862 a test item whose end is never reached in its group",
        "fn f() { call(#[cfg(test)] const X) }\nfn h() { Command::new(\"sh\"); }",
        Some("sh"),
        false,
    ),
    (
        "#1897 the else of a test if is test code, as rustc gates the whole if",
        "fn f() { #[cfg(test)] if a { g() } else { Command::new(\"sh\"); } }",
        Some("sh"),
        true,
    ),
    (
        "#1904 the arm after a test arm ending in an if without a comma",
        "fn f(x: i32) { match x { #[cfg(test)] 1 => if x > 0 { 1 } else { 2 } _ => { Command::new(\"sh\"); } } }",
        Some("sh"),
        false,
    ),
    (
        "#1904 a test arm ending in an if without a comma",
        "fn f(x: i32) { match x { #[cfg(test)] 1 => if x > 0 { Command::new(\"sh\"); } else { } _ => () } }",
        Some("sh"),
        true,
    ),
    // real test items stay test code
    (
        "a test function",
        "#[cfg(test)] fn t() { Command::new(\"sh\"); }",
        Some("sh"),
        true,
    ),
    (
        "a test let statement",
        "fn f() { #[cfg(test)] let c = Command::new(\"sh\"); }",
        Some("sh"),
        true,
    ),
    (
        "a test macro item with braces",
        "#[cfg(test)] m! { Command::new(\"sh\") }",
        Some("sh"),
        true,
    ),
    (
        "a test macro item reached by a path",
        "#[cfg(test)] a::m! { Command::new(\"sh\") }\nfn f() {}",
        Some("sh"),
        true,
    ),
];

/// Sources that declare `mod t;` once, directly under `#[cfg(test)]`, with only a visibility or `unsafe` between.
const UNDER_CFG_TEST: &[&str] = &[
    "#[cfg(test)] mod t;",
    "#[cfg(test)] unsafe mod t;",
    "#[cfg(test)] pub unsafe mod t;",
    "#[cfg(test)] pub(crate) mod t;",
    "#[cfg(test)] pub(super) mod t;",
    "#[cfg(test)] pub(self) mod t;",
    "#[cfg(test)]\n#[path = \"t_tests.rs\"]\nmod t;",
];

/// Sources whose `mod t;` is not directly under `#[cfg(test)]`.
const NOT_UNDER_CFG_TEST: &[&str] = &[
    "mod t;",
    "#[cfg(test)] fn f() {}\nmod t;",
    "#[cfg(test)] use a::b;\nmod t;",
    "#[cfg(test)] mod t;\nmod t;",
    "#[cfg(test)] const X: u8 = 1;\nmod t;",
];

/// The program and the test flag of each `Command::new` call of `src`; any other use of `Command` is a panic.
fn calls(src: &str) -> Vec<(Option<String>, bool)> {
    command_uses(src)
        .into_iter()
        .map(|u| match u {
            CommandUse::Call {
                program, in_test, ..
            } => (program, in_test),
            CommandUse::Indirect { what, .. } => panic!("not a call ({what}): {src}"),
        })
        .collect()
}

/// The cases whose test flag is not the one wanted, each as `what: source`; all of them are listed, not the first.
fn wrong_test_flags() -> Vec<String> {
    let mut wrong = Vec::new();
    for (what, src, program, in_test) in PROGRAM_CASES {
        let want = (program.map(str::to_string), *in_test);
        if calls(src) != [want] {
            wrong.push(format!("{what}: {src}"));
        }
    }
    wrong.extend(super::gated_cases::wrong_in_test_flags());
    wrong
}

/// Run every item case and the path tail case.
pub fn check_item_cases() {
    let wrong = wrong_test_flags();
    assert!(wrong.is_empty(), "wrong test flag:\n{}", wrong.join("\n"));
    for (what, src, program, _) in PROGRAM_CASES {
        let arg = program.map_or_else(|| "argument".to_string(), |p| format!("\"{p}\""));
        let texts: Vec<String> = command_new_calls(src).into_iter().map(|(_, s)| s).collect();
        assert_eq!(texts, [format!("Command::new({arg})")], "{what}: {src}");
    }
    for src in UNDER_CFG_TEST {
        assert!(
            declared_under_cfg_test(src, "t"),
            "not under cfg(test): {src}"
        );
    }
    for src in NOT_UNDER_CFG_TEST {
        assert!(!declared_under_cfg_test(src, "t"), "under cfg(test): {src}");
    }
    // `$ :: a` (text only a macro can hold) continues a path like `$a :: b` does, also as the first tokens of a source
    let tail = paths(&tokenize("$::a::b(1);"));
    assert!(
        tail.iter()
            .all(|p| p.segs.first().map(String::as_str) != Some("a")),
        "{tail:?}"
    );
}

//! The function a site is named after (#1929): the innermost one around it. An allowlist entry is keyed by this name, so
//! choosing the outermost function would key (and hide) a nested function's site under the wrong name.

use super::items::Items;
use super::tokens::Code;

/// The function name `func_at` gives for the token that is the identifier `marker` in `src`.
fn func_of(src: &str, marker: &str) -> String {
    let code = Code::read(src);
    let items = Items::read(&code);
    let at = (0..code.len())
        .find(|&k| code.id(k) == Some(marker))
        .unwrap_or_else(|| panic!("no {marker} in {src}"));
    items.func_at(at)
}

#[test]
fn a_site_in_a_nested_function_is_named_after_the_inner_one() {
    let src = "fn outer() { before; fn inner() { in_inner } after }";
    assert_eq!(func_of(src, "in_inner"), "inner");
    // after the inner function ends, the outer one is the innermost again
    assert_eq!(func_of(src, "after"), "outer");
    assert_eq!(func_of(src, "before"), "outer");
}

#[test]
fn three_levels_and_siblings_each_name_their_own_function() {
    let src = "fn a() { fn b() { fn c() { deep } mid } fn d() { sibling } top }";
    assert_eq!(func_of(src, "deep"), "c");
    assert_eq!(func_of(src, "mid"), "b");
    assert_eq!(func_of(src, "sibling"), "d");
    assert_eq!(func_of(src, "top"), "a");
}

#[test]
fn a_site_outside_any_function_has_no_name() {
    assert_eq!(
        func_of("static S: u8 = outside; fn f() { x }", "outside"),
        ""
    );
}

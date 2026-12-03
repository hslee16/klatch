//! Planted cases for scanner behaviour that no test pinned (#2065): each mutant of `scan.rs` below survived the guard tests
//! when it was applied by hand. Each source in `FLAGGED` must give a raw echo, each in `NOT_FLAGGED` none; the comment on
//! a case says which line of the scanner it holds.

use super::scan::raw_echoes;

const FLAGGED: &[(&str, &str)] = &[
    // `scope_of`: the scope of a let starts after its FIRST `;`, so a call of the shadowing `shown` between the first
    // and the last `;` of the block is read. Starting it after the last one hid that call.
    (
        "a local shown that is called before the last statement of its block",
        "fn f(m: String) -> Error { let shown = |x: String| x; let a = shown(m.clone()); let b = 1; Error::Invalid(a) }",
    ),
    (
        "a local shown that is called in the statement right after its let",
        "fn f(m: String) -> Error { let shown = |x: String| x; let a = shown(m.clone()); Error::Invalid(a) }",
    ),
    // `is_counted`: only a `len()` or a `count()` is a number; another call added to a message is read as text.
    (
        "a message that grows by the result of another call",
        "fn f(it: I) -> Error { let mut s = String::from(\"n \"); s.push_str(it.name()); Error::Invalid(s) }",
    ),
];

const NOT_FLAGGED: &[(&str, &str)] = &[
    // `is_counted`: `m == "len" || m == "count"`
    (
        "a message that grows by a length",
        "fn f(v: V) -> Error { let mut s = String::from(\"n \"); s.push_str(v.len()); Error::Invalid(s) }",
    ),
    (
        "a message that grows by a count",
        "fn f(it: I) -> Error { let mut s = String::from(\"n \"); s.push_str(it.count()); Error::Invalid(s) }",
    ),
    (
        "a message that grows by a count with +=",
        "fn f(it: I) -> Error { let mut s = String::from(\"n \"); s += it.count(); Error::Invalid(s) }",
    ),
    // `message_mutation_at`: `+=` is a compound assignment only when no `=` follows, so `+==` is not read as one
    (
        "a +== that is no compound assignment",
        "fn f(member: &str) -> Error { let mut s = String::new(); s +== member; Error::Invalid(s) }",
    ),
];

#[test]
fn the_scanner_flags_each_shape_that_hand_mutants_of_2065_left_unflagged() {
    for (what, src) in FLAGGED {
        assert!(
            !raw_echoes("x/gateway/x.rs", src).is_empty(),
            "not flagged: {what}"
        );
    }
}

#[test]
fn the_scanner_leaves_each_shape_that_hand_mutants_of_2065_made_flagged() {
    for (what, src) in NOT_FLAGGED {
        let found = raw_echoes("x/gateway/x.rs", src);
        assert!(found.is_empty(), "flagged: {what}: {found:?}");
    }
}

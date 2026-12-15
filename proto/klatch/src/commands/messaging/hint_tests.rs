use super::*;

#[test]
fn a_discovered_name_is_followed_by_the_exact_variable_to_use_next() {
    let hint = join_hint("klatch-1b", true).unwrap();
    assert!(hint.contains("KLATCH_NAME=klatch-1b") && hint.contains("--discover"));
}

#[test]
fn a_typed_name_needs_no_hint() {
    assert_eq!(join_hint("alice", false), None);
}

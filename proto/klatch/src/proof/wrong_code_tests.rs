//! A refused recovery code is called a wrong recovery code, never a wrong passphrase (#2551). Only the text differs:
//! what is charged and what is let in are pinned in `tests`.

use super::tests::{Typed, at, store, with_pass};
use super::*;

const CODE_TEXT: &str = "wrong recovery code; nothing was done";

#[test]
fn a_refused_code_at_reset_is_called_a_wrong_recovery_code() {
    // a different code and an empty one read the same, so the text tells nothing about what was typed
    for typed in ["KLATCH-ZZZZ EFGH", ""] {
        let s = store();
        with_pass(&s);
        let e = reset(
            &s,
            "KLATCH-ABCD EFGH",
            &mut Typed::new(&[typed]),
            at(1),
            &Unlock::new(),
        )
        .unwrap_err();
        assert_eq!(e.to_string(), CODE_TEXT, "{typed:?}");
    }
}

/// The terminal refuses an entry (too long, or not UTF-8) with `Wrong` before anything can compare it.
struct RefusedEntry;

impl Prompt for RefusedEntry {
    fn terminal(&self) -> String {
        "ttys001/s1".into()
    }
    fn secret(&mut self, _label: &str) -> Result<Zeroizing<String>, ProofError> {
        Err(ProofError::Wrong)
    }
}

#[test]
fn an_entry_the_terminal_refuses_at_a_code_prompt_is_called_a_wrong_recovery_code_and_is_not_charged()
 {
    let s = store();
    with_pass(&s);
    let e = reset(&s, "KLATCH-ABCD", &mut RefusedEntry, at(1), &Unlock::new()).unwrap_err();
    assert_eq!(e.to_string(), CODE_TEXT);
    assert_eq!(s.policy_get(limit::KEY).unwrap(), None);
    let e = prove_by_recovery_code("KLATCH-ABCD", &mut RefusedEntry, "a test").unwrap_err();
    assert_eq!(e.to_string(), CODE_TEXT);
}

#[test]
fn a_wrong_passphrase_is_still_called_a_wrong_passphrase() {
    let s = store();
    with_pass(&s);
    let text = "wrong passphrase; nothing was done";
    let e = prove(
        &s,
        &mut Typed::new(&["not it"]),
        at(1),
        &Unlock::new(),
        "a test",
    )
    .unwrap_err();
    assert_eq!(e.to_string(), text);
    let e = prove(&s, &mut RefusedEntry, at(2), &Unlock::new(), "a test").unwrap_err();
    assert_eq!(e.to_string(), text);
}

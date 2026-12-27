//! A refused recovery code is called a wrong recovery code, never a wrong passphrase (#2551), and the wait of an
//! attempt limit does not speak of passphrases where none was typed (#2569). Only the text differs: what is charged
//! and what is let in are pinned in `tests`.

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

/// The recovery code typed at `restore` is matched by its words, whatever their spacing and case.
#[test]
fn the_recovery_code_at_a_restore_prompt_is_matched_without_regard_to_spacing_and_case() {
    let typed = &mut Typed::new(&["  klatch-abcd \t  efgh "]);
    prove_by_recovery_code("KLATCH-ABCD EFGH", typed, "a test").unwrap();
    let joined = &mut Typed::new(&["KLATCH-ABCDEFGH"]);
    let e = prove_by_recovery_code("KLATCH-ABCD EFGH", joined, "a test").unwrap_err();
    assert_eq!(e, ProofError::WrongCode);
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

/// The wait of the per-terminal count, which passphrases and recovery codes share (#2569).
fn says_wrong_attempts(e: ProofError) {
    assert_eq!(
        e.to_string(),
        "too many wrong attempts; try again in 30 seconds"
    );
}

#[test]
fn the_wait_after_wrong_codes_at_reset_names_neither_kind_of_attempt() {
    let s = store();
    with_pass(&s);
    let code = |typed: &str| {
        reset(
            &s,
            "KLATCH-ABCD",
            &mut Typed::new(&[typed]),
            at(100),
            &Unlock::new(),
        )
        .unwrap_err()
    };
    for _ in 0..limit::FREE {
        code("KLATCH-ZZZZ");
    }
    says_wrong_attempts(code("KLATCH-ABCD"));
    // the passphrase prompt of the same terminal waits on the same count, and no passphrase was typed
    let e = prove(&s, &mut Typed::new(&[]), at(100), &Unlock::new(), "a test").unwrap_err();
    says_wrong_attempts(e);
}

#[test]
fn the_wait_of_the_file_limit_of_recover_and_restore_is_about_recovery_attempts() {
    // `recover` and `restore` both charge this limit before a code is checked; it counts every attempt
    let d = crate::store::test_dir::TestDir::new("2569-file-limit");
    let db = d.join("rooms.db");
    for _ in 0..limit::FREE {
        charge_file_limit(&db).unwrap();
    }
    let text = charge_file_limit(&db).unwrap_err().to_string();
    let secs = text
        .strip_prefix("too many recovery attempts; try again in ")
        .and_then(|t| t.strip_suffix(" seconds"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!((1..=30).contains(&secs.parse::<i64>().unwrap()), "{text}");
}

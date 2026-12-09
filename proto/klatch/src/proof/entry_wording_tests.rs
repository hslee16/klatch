//! A prompt that is not for the passphrase does not answer in passphrase words (#2594): the scrub term, the recovery
//! code and the typed confirmation each say what was asked for, without echoing what was typed.

use super::*;

#[test]
fn a_stopped_read_names_what_was_asked_for() {
    assert_eq!(
        ProofError::Aborted.to_string(),
        "no passphrase was entered; nothing was done"
    );
    assert_eq!(
        ProofError::Aborted.at_a_code_prompt().to_string(),
        "no recovery code was entered; nothing was done"
    );
    assert_eq!(
        ProofError::Aborted.at_a_scrub_prompt().to_string(),
        "no scrub term was entered; nothing was changed"
    );
    assert_eq!(
        ProofError::Aborted.at_a_confirmation().to_string(),
        "no confirmation was entered; nothing was changed"
    );
}

#[test]
fn an_unreadable_confirmation_is_not_a_wrong_passphrase() {
    let text = ProofError::Wrong.at_a_confirmation().to_string();
    assert!(!text.contains("passphrase"), "{text}");
    assert!(text.contains("not confirmed"), "{text}");
    assert!(text.contains("1024 bytes"), "{text}");
}

#[test]
fn other_refusals_pass_through_unchanged() {
    assert_eq!(
        ProofError::NoTerminal.at_a_confirmation(),
        ProofError::NoTerminal
    );
    assert_eq!(
        ProofError::NoTerminal.at_a_scrub_prompt(),
        ProofError::NoTerminal
    );
}

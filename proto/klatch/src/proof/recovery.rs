//! The proofs made with the store's recovery code instead of the admin passphrase: `reset-passphrase`, `restore` and
//! `recover`, and the count of attempts kept beside a store that cannot be read (`filelimit`).

use super::*;
use subtle::ConstantTimeEq;

/// Reset the passphrase with the store's recovery code, for a person who forgot it. `expected` is the code of the
/// store key as `klatch admin recovery` shows it. The attempt is charged like a passphrase attempt (the same
/// limit), the comparison is constant time, and what was typed is never kept. Whoever holds the recovery code can
/// already restore the key and so read the whole store: resetting the passphrase gives them nothing more.
pub fn reset<S: PolicyStore + ?Sized>(
    store: &S,
    expected: &str,
    prompt: &mut dyn Prompt,
    at: At,
    unlock: &Unlock,
) -> Result<AdminProof, ProofError> {
    let term = prompt.terminal();
    let opened = at;
    let at = opened.after_prompt();
    let wait = limit::wait_secs(store, &term, at.unix)?;
    if wait > 0 {
        audit_throttled(
            store,
            "proof-locked",
            "",
            &format!("wait {wait}s terminal={term}"),
            at.unix,
        );
        return Err(ProofError::Locked(wait));
    }
    let typed = prompt
        .secret("recovery code")
        .map_err(ProofError::at_a_code_prompt)?;
    let at = opened.after_prompt();
    let count = match limit::charge(store, &term, at.unix)? {
        Ok(c) => c,
        Err(wait) => return Err(ProofError::Locked(wait)),
    };
    if !code_matches(&typed, expected) {
        alarm::failed(
            store,
            "recovery",
            &format!("failures={count} terminal={term}"),
            at.unix,
        );
        return Err(ProofError::WrongCode);
    }
    let new = ask_new(prompt)?;
    let v = Verifier::create(&new, verifier::CURRENT).map_err(ProofError::Store)?;
    store_verifier(store, &v, at.unix)?;
    limit::clear(store, &term, at.unix)?;
    audit(store, "passphrase-reset", "", "by recovery code", at.unix);
    unlock.open(opened, &v.id());
    Ok(AdminProof(()))
}

/// The proof for `admin restore` when the store is lost or damaged (so the verifier cannot be read): the person types
/// the store's recovery code, which is compared in constant time with the code of the key in the keystore. The failure
/// limit (#1281) is kept in a file beside the store, since the store is unreadable (`filelimit`); `settle_recovery_attempts`
/// audits it once the store opens again. Private checks below build the proof; nothing outside this
/// module can build one from a bare yes.
pub fn recovery_proof_for_restore(
    db: &std::path::Path,
    prompt: &mut dyn Prompt,
    what: &str,
) -> Result<AdminProof, ProofError> {
    check_shown_whole(what)?;
    let key = crate::member::custody::current_key(db)
        .map_err(|e| ProofError::Store(e.to_string()))?
        .ok_or_else(
            || match crate::member::custody::nothing_to_check_a_code_against(db) {
                Some(why) => ProofError::Rejected(no_store_way_out(db, why)),
                None => ProofError::Rejected(
                    "this store has no key; restore the key first with `klatch admin recover`"
                        .into(),
                ),
            },
        )?;
    charge_file_limit(db)?;
    note_if_wrong(
        db,
        prove_by_recovery_code(&crate::keys::recovery_code(&key), prompt, what),
    )
}

/// The proof for `admin restore FILE` on an empty machine (no key, nothing at the store path, #2367): the recovery
/// code typed is accepted only if the key it makes opens the backup, after the full page check a restore runs on a
/// backup. The key comes back with the proof, to be installed with the backup. The failure limit is the one of every
/// recovery attempt (a file beside the store path, `filelimit`), charged before the code is asked for, so an attempt
/// that is killed still counts. A file that cannot be a backup (missing, empty, a plaintext database) is refused first
/// and counted for nothing, because no code could be tried against it. A backup that has damaged pages is refused
/// and says so, not "wrong" (the attempt stays charged: it was made).
pub fn recovery_proof_for_restore_onto_nothing(
    db: &std::path::Path,
    backup: &std::path::Path,
    prompt: &mut dyn Prompt,
    what: &str,
) -> Result<(AdminProof, crate::keys::Key), ProofError> {
    use crate::store::encrypt::{OpenCheck, check_backup};
    check_shown_whole(what)?;
    if let Some(why) = crate::member::custody::nothing_to_check_a_code_against(backup) {
        return Err(ProofError::Rejected(format!(
            "{} cannot be restored: {}. So no recovery code was asked for, and nothing was counted or changed",
            crate::domain::shown_path(backup),
            crate::domain::shown(why)
        )));
    }
    if let Some(dir) = db.parent().filter(|d| !d.as_os_str().is_empty()) {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| ProofError::Store(format!("cannot make the store directory: {e}")))?;
    }
    charge_file_limit(db)?;
    let typed = prompt
        .secret(&format!(
            "recovery code to approve `{}`",
            crate::domain::shown(what)
        ))
        .map_err(ProofError::at_a_code_prompt)?;
    let proved = match crate::keys::restore(&typed) {
        // a code that is not one, and a code of another store, are told the same way
        Err(_) => Err(ProofError::WrongCode),
        Ok(key) => match check_backup(db, backup, &key) {
            Ok(OpenCheck::Whole) => Ok((AdminProof(()), key)),
            Ok(OpenCheck::WrongKey) => Err(ProofError::WrongCode),
            Ok(OpenCheck::Damaged(n)) => Err(ProofError::Rejected(format!(
                "that recovery code opens the backup, but {} of its pages are damaged, so it was not restored and nothing was changed (the attempt is on record; `klatch doctor` shows the count)",
                crate::domain::shown(n.to_string())
            ))),
            Err(e) => Err(ProofError::Store(e.to_string())),
        },
    };
    note_if_wrong(db, proved)
}

/// A wrong code is said on stderr with the count on record, so failed guesses that never settle are not silent (#1636).
fn note_if_wrong<T>(db: &std::path::Path, proved: Result<T, ProofError>) -> Result<T, ProofError> {
    if matches!(proved, Err(ProofError::WrongCode)) {
        eprintln!("{}", failed_attempt_note(db));
    }
    proved
}

/// Charge one attempt to the file limit of a store that cannot be read; a wait not over is `LockedRecovery`.
pub(super) fn charge_file_limit(db: &std::path::Path) -> Result<(), ProofError> {
    use filelimit::Charge;
    let now = crate::member::now();
    filelimit::charge(db, now).map_err(|c| match c {
        Charge::Wait(s) => ProofError::LockedRecovery(s),
        Charge::Io(e) => ProofError::Store(format!(
            "cannot keep the count of recovery attempts, so none is allowed: {e}"
        )),
    })
}

/// How many recovery attempts are recorded for the store at `db` and not yet settled (`klatch doctor` shows it).
pub fn recovery_attempts_recorded(db: &std::path::Path) -> u32 {
    filelimit::attempts(db)
}

/// "1 recovery attempt is" or "N recovery attempts are".
pub fn attempts_phrase(n: u32) -> String {
    if n == 1 {
        "1 recovery attempt is".into()
    } else {
        format!("{n} recovery attempts are")
    }
}

/// The file of recovery attempts for the store at `db`.
pub fn recovery_attempts_file(db: &std::path::Path) -> std::path::PathBuf {
    filelimit::path_for(db)
}

/// The line written to stderr when a recovery code was wrong: how many attempts the store has on record.
pub fn failed_attempt_note(db: &std::path::Path) -> String {
    format!(
        "klatch: that recovery code was wrong; {} on record in {} until a recovery succeeds (`klatch doctor` shows the count)",
        attempts_phrase(filelimit::attempts(db)),
        crate::domain::shown_path(&filelimit::path_for(db))
    )
}

/// The store opens again after a recovery or restore: audit the attempts made while it could not be read.
pub fn settle_recovery_attempts<S: PolicyStore + ?Sized>(db: &std::path::Path, store: &S) {
    filelimit::settle(db, store, crate::member::now());
}

/// The proof for `admin recover` (the store key) when the key is lost: the recovery code given is the credential,
/// and it counts only if the key it makes opens an existing ENCRYPTED store file. No store, an empty or a plaintext
/// one, or a key that does not open it, is refused: no code is good where there is nothing to check it against.
/// With nothing to check against no code is tried, so none is called wrong or counted (#2367).
pub fn recovery_proof_for_recover(
    db: &std::path::Path,
    code: &str,
) -> Result<AdminProof, ProofError> {
    let key = crate::keys::restore(code).map_err(|e| ProofError::Rejected(e.to_string()))?;
    if let Some(why) = crate::member::custody::nothing_to_check_a_code_against(db) {
        return Err(ProofError::Rejected(no_store_way_out(db, why)));
    }
    charge_file_limit(db)?;
    note_if_wrong(
        db,
        prove_by_key_that_opens(crate::member::custody::opens_encrypted_store(db, &key)),
    )
}

/// What to say where a recovery code cannot be checked (`why`), with the way to bring a backup back there (#2367).
fn no_store_way_out(db: &std::path::Path, why: &'static str) -> String {
    format!(
        "A recovery code cannot be checked at {0}: {1}. So nothing was counted or changed. To bring back a backup here: where there is no store file and no key, run `klatch admin restore FILE` (it asks for the recovery code and installs the backup with its key). Otherwise move away any file at that path and any beside it ending in -wal, -journal or -shm, copy the backup file to {0}, then run `klatch admin recover` (it checks the code against the copy). Do this before any other klatch command uses this store, because that would make a new store and a new key",
        crate::domain::shown_path(db),
        crate::domain::shown(why)
    )
}

pub(super) fn prove_by_recovery_code(
    expected: &str,
    prompt: &mut dyn Prompt,
    what: &str,
) -> Result<AdminProof, ProofError> {
    let typed = prompt
        .secret(&format!("recovery code to approve `{what}`"))
        .map_err(ProofError::at_a_code_prompt)?;
    if code_matches(&typed, expected) {
        Ok(AdminProof(()))
    } else {
        Err(ProofError::WrongCode)
    }
}

/// Whether the recovery code typed is the one expected: the words, whatever their spacing and case, compared in
/// constant time when the lengths agree.
fn code_matches(typed: &str, expected: &str) -> bool {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_uppercase()
    };
    let (a, b) = (norm(typed), norm(expected));
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

fn prove_by_key_that_opens(opens: bool) -> Result<AdminProof, ProofError> {
    if opens {
        Ok(AdminProof(()))
    } else {
        Err(ProofError::WrongCode)
    }
}

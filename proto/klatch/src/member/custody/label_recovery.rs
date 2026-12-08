//! Putting a sealed label's key back from its recovery code (#2368). A code is only a key; any well formed one parses.
//! So one is stored only after it opened a sealed text of that label, in the store or in an archive file, as the store
//! key's code is only taken when it opens the store. Without that, the code of the store or of another label could
//! take the label's place: new messages sealed under it, the earlier ones unreadable and the right code refused.

use super::*;
use crate::keys::label_key_name;

/// Put a sealed label's key back from its recovery code. It is refused if a different key is already there, and
/// when the label has no key, if the code opens no sealed text of the label.
pub fn restore_label_key(db: &Path, label: &str, key: &Key) -> Result<()> {
    restore_label_key_in(db, &key_home(db), label, key)
}

pub(super) fn restore_label_key_in(db: &Path, kh: &KeyHome, label: &str, key: &Key) -> Result<()> {
    // held from the look to the write, so `seal-label` cannot make a key in between
    let _lock = lock_store_dir(db)?;
    let name = label_key_name(&kh.name, label);
    match kh.source.get(&name)? {
        Some(existing) if existing != *key => bail!(
            "label {label} already has a different key; remove it from the {} first",
            kh.source.describe()
        ),
        Some(_) => {}
        None => check_opens_the_label(db, kh, label, key)?,
    }
    kh.source.put(&name, key)?;
    Ok(())
}

/// Succeeds only when `key` opens a sealed text of `label`. It changes nothing of the label.
fn check_opens_the_label(db: &Path, kh: &KeyHome, label: &str, key: &Key) -> Result<()> {
    if let Some(why) = nothing_to_check_a_code_against(db) {
        bail!(
            "the code for label {label} cannot be checked: {why}. So nothing was changed",
            label = crate::domain::shown(label),
            why = crate::domain::shown(why)
        );
    }
    let no_store_key =
        || anyhow::anyhow!("this store has no key; run `klatch admin recover` for it first");
    let store = open_keyed(db, kh, kh.source.get(&kh.name)?.ok_or_else(no_store_key)?)?;
    // open_keyed may have finished a store key rotation, so the store key is read once more
    let store_key = kh.source.get(&kh.name)?.ok_or_else(no_store_key)?;
    let (live, live_opened, _) = store.label_open_counts(label, key, key)?;
    if live_opened > 0 {
        return Ok(());
    }
    // every sealed text of a label may have been archived
    let archived =
        crate::store::archived_label_opens(&db.with_file_name("archive"), &store_key, label, key)?;
    if archived.opened > 0 {
        return Ok(());
    }
    let unread = if archived.unread.is_empty() {
        String::new()
    } else {
        format!(
            ". Archive files that could not be read: {}",
            archived.unread.join("; ")
        )
    };
    if live + archived.sealed > 0 {
        bail!(
            "that recovery code does not open any sealed text of label {label}; nothing was changed. Each label has a code of its own, which `klatch admin recovery` printed on the line that starts `label {label}:`{unread}",
            label = crate::domain::shown(label)
        );
    }
    if crate::store::areas::PolicyStore::policy_get(&store, &format!("sealed:{label}"))?.is_none() {
        bail!(
            "label {label} is not sealed and has no sealed text, so it has no key to put back; nothing was changed{unread}",
            label = crate::domain::shown(label)
        );
    }
    bail!(
        "label {label} has no sealed text that a recovery code could be checked against, so none is taken; nothing was changed. If nothing sealed under it is left to read (backups included), `klatch admin seal-label {label}` makes a new key{unread}",
        label = crate::domain::shown(label)
    );
}

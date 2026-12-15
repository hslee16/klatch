//! The commands about the key and the store file: they need the keystore as well as the gateway, and each one is in
//! the audit. `key_command` sends each to its own function.

use super::route::{ArchiveAct, KeyAct, Keystore};
use super::*;
use klatch::store::encrypt::Replaced;
use std::path::Path;

/// What every keystore command needs: where the store is, and who the audit says did it (the principal of the proof).
pub(super) struct KeyCtx<'a> {
    pub db: &'a Path,
    pub who: Principal,
}

impl KeyCtx<'_> {
    fn gateway(&self) -> Result<Gateway<SqliteStore>> {
        Ok(Gateway::new(
            custody::open_store(self.db)?,
            CliClock,
            RequireHuman::new(AllowAll),
        ))
    }

    /// Record an act in the audit.
    pub fn note(&self, action: &str, outcome: &str) -> Result<()> {
        Ok(self
            .gateway()?
            .admin_note(&self.who, (action, ""), outcome)?)
    }

    /// The store key, or an error saying `why` there is none.
    pub fn key_or(&self, why: &str) -> Result<klatch::keys::Key> {
        custody::current_key(self.db)?.ok_or_else(|| anyhow::anyhow!("{why}"))
    }
}

/// What the guard is asked before the act: the command's own name.
fn action_name(route: &Keystore) -> &'static str {
    match route {
        Keystore::Key(KeyAct::Recovery) => "recovery",
        Keystore::Key(KeyAct::Recover { .. }) => "recover",
        Keystore::Key(KeyAct::SealLabel { .. }) => "seal-label",
        Keystore::Key(KeyAct::RotateKey) => "rotate-key",
        Keystore::Key(KeyAct::RotateLabelKey { .. }) => "rotate-label-key",
        Keystore::Key(KeyAct::Backup { .. }) => "backup",
        Keystore::Key(KeyAct::Restore { .. }) => "restore",
        Keystore::Key(KeyAct::RunArchive { .. }) => "run-archive",
        Keystore::Key(KeyAct::Export { .. }) => "export",
        Keystore::Key(KeyAct::Stats { .. }) => "stats",
        Keystore::Archive(ArchiveAct::Retention { .. }) => "retention",
        Keystore::Archive(ArchiveAct::Archive { .. }) => "archive",
        Keystore::Archive(ArchiveAct::RestoreArchive { .. }) => "restore-archive",
        Keystore::Archive(ArchiveAct::Archives) => "archives",
    }
}

/// Run a keystore act. The proof is the argument that makes it callable at all, and the gateway's guard is asked
/// for the act by name before anything touches the key or the store file (#1233).
pub(super) fn key_command(
    db: &Path,
    proof: &klatch::proof::AdminProof,
    route: Keystore,
) -> Result<()> {
    let ctx = KeyCtx {
        db,
        who: proof.principal(),
    };
    // The guard is asked on a gateway over a store of its own (in memory): the keystore family must be gated
    // BEFORE it opens the real store, because some acts (`recover`, `restore`) run exactly when there is no usable
    // key and opening the store would make one. The guard decides on the principal alone here; the act's own audit
    // row is written to the real store.
    Gateway::new(
        SqliteStore::open_in_memory()?,
        CliClock,
        RequireHuman::new(AllowAll),
    )
    .admin_authorize(&ctx.who, action_name(&route), "")?;
    match route {
        Keystore::Key(act) => key_act(&ctx, act),
        Keystore::Archive(act) => archive::archive_command(&ctx, act),
    }
}

fn key_act(ctx: &KeyCtx, act: KeyAct) -> Result<()> {
    match act {
        KeyAct::Recovery => recovery(ctx),
        KeyAct::Recover { code, label } => recover(ctx, code, label.as_deref()),
        KeyAct::SealLabel { label, keep_plain } => add_label_seal(ctx, &label, keep_plain),
        KeyAct::RotateKey => rotate_key(ctx),
        KeyAct::RotateLabelKey { label } => rotate_label_key(ctx, &label),
        KeyAct::Backup { file } => backup(ctx, &file),
        KeyAct::Restore { file } => restore(ctx, &file),
        KeyAct::RunArchive { file, run } => run_archive(ctx, &file, &run),
        KeyAct::Export { room, json } => export::export(ctx, &room, json),
        KeyAct::Stats {
            room,
            since,
            top,
            json,
        } => stats::stats(ctx, room, since, top, json),
    }
}

fn recovery(ctx: &KeyCtx) -> Result<()> {
    let key = ctx.key_or("this store has no key yet; run any klatch command to make one")?;
    ctx.note("recovery-show", "")?;
    println!("{}", *klatch::keys::recovery_code(&key));
    let gateway = ctx.gateway()?;
    for label in gateway.sealed_labels()? {
        if let Some(k) = custody::label_key(ctx.db, &label)? {
            println!("label {label}: {}", *klatch::keys::recovery_code(&k));
        }
    }
    println!(
        "Keep these codes somewhere safe and private. Each restores one key; they are not stored anywhere else."
    );
    Ok(())
}

fn recover(
    ctx: &KeyCtx,
    code: Option<zeroize::Zeroizing<String>>,
    label: Option<&str>,
) -> Result<()> {
    let code = match code {
        Some(c) => c,
        None => klatch::proof::read_recovery_code().map_err(anyhow::Error::from)?,
    };
    let key = klatch::keys::restore(&code).map_err(|e| anyhow::anyhow!("{e}"))?;
    match label {
        Some(l) => custody::restore_label_key(ctx.db, l, &key)?,
        None => custody::restore_key(ctx.db, &key)?,
    }
    if !ctx.db.exists() {
        // an audit row would make a new empty store, which klatch refuses beside an existing key (#2856)
        println!("the key is back in place; there is no store file here, so nothing was audited");
        return Ok(());
    }
    ctx.note("recover-key", label.unwrap_or(""))?;
    println!("the key is back in place");
    Ok(())
}

/// The audit outcome for reading a run out of an archive; the path is the `--file` flag (#1805).
fn archive_note(run: &str, file: &Path) -> String {
    format!("{run} from {}", klatch::domain::shown_path(file))
}

fn run_archive(ctx: &KeyCtx, file: &Path, run: &str) -> Result<()> {
    let key = ctx.key_or("this store has no key to open an archive with")?;
    let text = run::read_archive(file, &key, run)?;
    // audited before anything is printed
    ctx.note("run-archive", &archive_note(run, file))?;
    print!("{text}");
    Ok(())
}

fn add_label_seal(ctx: &KeyCtx, label: &str, keep_plain: bool) -> Result<()> {
    let gateway = ctx.gateway()?;
    // a bad label makes no key
    gateway.check_sealable(label)?;
    // the key comes first: the messages already under the label are sealed with it in the same step as the marking
    let made = custody::ensure_label_key(ctx.db, label)?;
    let converted = if keep_plain {
        gateway.admin_seal_label_keep_plain(&ctx.who, label)?;
        None
    } else {
        gateway.use_label_keys(custody::label_ring(ctx.db, &[label.to_string()])?);
        let n = gateway.admin_seal_label(&ctx.who, label)?;
        // archive files made before the label was sealed hold the same plain text (#1153); a repeat finishes a crash
        let files = custody::wrap_label_archives(ctx.db, label)?;
        if files > 0 {
            println!("sealed the earlier text of the label in {files} archive file(s)");
        }
        Some(n)
    };
    println!(
        "label {label} is sealed: new messages under it are stored encrypted under a key of their own"
    );
    match converted {
        Some(n) => println!("converted {n} earlier message text(s) of the label to sealed text"),
        None => println!(
            "earlier messages were left as plain text (`klatch admin seal-label {label}` without --keep-plain seals them)"
        ),
    }
    if made {
        println!(
            "a key was made for it; `klatch admin recovery` shows the code that restores it. Keep that code: a sealed label whose key is lost cannot be read again."
        );
    }
    Ok(())
}

/// The line after a backup; the path is the `--file` flag (#1805).
fn backup_done(file: &Path) -> String {
    format!(
        "wrote an encrypted backup to {} (it opens only with this store's key: keep the recovery code too)",
        klatch::domain::shown_path(file)
    )
}

/// The line after a restore; the path is the `--file` flag (#1805). The name of the kept store is that of the store
/// with a suffix of ours; it is shown escaped like any path.
fn restore_done(file: &Path, replaced: &Replaced) -> String {
    let name = |kept: &Path| {
        klatch::domain::shown_path(Path::new(kept.file_name().unwrap_or(kept.as_os_str())))
    };
    let after = match replaced {
        Replaced::Nothing => "there was no store to keep".to_string(),
        Replaced::Kept(kept) => {
            format!(
                "the store it replaced is kept as {} beside it, and klatch never removes it",
                name(kept)
            )
        }
        Replaced::Damaged(kept) => format!(
            "the store it replaced did not open with this store's key (damaged, or under another key): it is kept as {} beside it, with its log if it had one, and klatch never removes it",
            name(kept)
        ),
    };
    format!("restored {}; {after}", klatch::domain::shown_path(file))
}

/// The file of a `--file` flag as the audit keeps it: escaped, because the listing flattens only control characters
/// and a bidi override or a zero width character in a stored path would show (#1809).
pub(super) fn audit_path(file: &Path) -> String {
    klatch::domain::shown_path(file)
}

fn backup(ctx: &KeyCtx, file: &Path) -> Result<()> {
    let key = ctx.key_or("this store has no key yet; nothing to back up")?;
    custody::open_store(ctx.db)?.backup_to(file, &key)?;
    ctx.note("backup", &audit_path(file))?;
    println!("{}", backup_done(file));
    Ok(())
}

fn restore(ctx: &KeyCtx, file: &Path) -> Result<()> {
    let key =
        ctx.key_or("this store has no key; restore the key first with `klatch admin recover`")?;
    let replaced = klatch::store::encrypt::restore_backup(ctx.db, file, &key)?;
    // a backup is an older store on purpose: the count kept for the file it replaced no longer describes it (#2868)
    custody::forget_recorded_generation(ctx.db);
    ctx.note("restore", &audit_path(file))?;
    println!("{}", restore_done(file, &replaced));
    Ok(())
}

/// `restore FILE` on an empty machine (#2367): no key and nothing at the store path, and the proof has shown that the
/// recovery code opens the backup. The store and the key are installed together (the order of the writes is that of
/// `custody::install_backup_and_key`), nothing is replaced, and the act is asked of the guard first like every
/// keystore act. The audit row goes into the store that now exists.
pub(super) fn restore_onto_nothing(
    db: &Path,
    proof: &klatch::proof::AdminProof,
    file: &Path,
    key: &klatch::keys::Key,
) -> Result<()> {
    let ctx = KeyCtx {
        db,
        who: proof.principal(),
    };
    Gateway::new(
        SqliteStore::open_in_memory()?,
        CliClock,
        RequireHuman::new(AllowAll),
    )
    .admin_authorize(&ctx.who, "restore", "")?;
    custody::install_backup_and_key(db, file, key)?;
    custody::forget_recorded_generation(db);
    ctx.note("restore", &audit_path(file))?;
    println!("{}", restore_onto_nothing_done(file));
    Ok(())
}

/// The line after a restore onto an empty machine; the path is the `--file` flag (#1805).
fn restore_onto_nothing_done(file: &Path) -> String {
    format!(
        "restored {}; there was no store and no key, so the backup is now the store and the recovery code's key is its key",
        klatch::domain::shown_path(file)
    )
}

fn rotate_key(ctx: &KeyCtx) -> Result<()> {
    let key = custody::rotate_key(ctx.db)?;
    ctx.note("rotate-key", "")?;
    println!(
        "the store is now encrypted under a new key. The old key and the old recovery code no longer work."
    );
    println!("New recovery code: {}", *klatch::keys::recovery_code(&key));
    println!(
        "The archive files were moved to the new key too. Backups made by `klatch admin backup` keep the key they were made under and open only with it."
    );
    Ok(())
}

fn rotate_label_key(ctx: &KeyCtx, label: &str) -> Result<()> {
    // a label that is unknown or the lowest cannot be sealed, so it has no key to rotate
    ctx.gateway()?.check_sealable(label)?;
    let key = custody::rotate_label_key(ctx.db, label)?;
    ctx.note("rotate-label-key", label)?;
    println!(
        "label {label} is now sealed under a new key. The old key and its recovery code open none of its messages."
    );
    println!(
        "New recovery code for label {label}: {}",
        *klatch::keys::recovery_code(&key)
    );
    println!(
        "Every message of the label in the store and in the archive files was moved. Workers launched with the old key hold a dead one: relaunch workers that hold this label."
    );
    println!(
        "Backups and archive copies made earlier keep the old key's text, so a leaked old key still opens those copies; remove them if that matters."
    );
    Ok(())
}

#[cfg(test)]
mod path_echo_tests {
    use crate::path_echo_fixture::{clean, nasty_gone};
    use klatch::store::encrypt::Replaced;

    #[test]
    fn the_backup_and_restore_lines_escape_the_file() {
        clean(&super::backup_done(&nasty_gone()));
        clean(&super::restore_done(&nasty_gone(), &Replaced::Nothing));
        clean(&super::restore_done(
            &nasty_gone(),
            &Replaced::Damaged(nasty_gone()),
        ));
        clean(&super::restore_onto_nothing_done(&nasty_gone()));
        clean(&super::archive_note("run-1", &nasty_gone()));
    }
}

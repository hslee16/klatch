//! The store's key, from the keystore (epic #152, #155): find it, make it on first use, convert a plaintext
//! database, and open the store. The key is never printed here, and a hook never prints a recovery code: showing it
//! is `klatch admin recovery`, behind the terminal gate.

use crate::keys::{Key, KeySource};
use crate::store::SqliteStore;
use crate::store::encrypt::is_plaintext;
use anyhow::{Result, bail};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

/// Where this store's key lives and under what name.
pub struct KeyHome {
    pub source: Box<dyn KeySource>,
    pub name: String,
    pub warning: Option<String>,
}

/// A directory for key files when there is no keystore: `$XDG_STATE_HOME/klatch/keys`, else
/// `$HOME/.local/state/klatch/keys`. Never beside the data, and never a relative path: a relative directory is the
/// working directory of whoever runs klatch (a repository, a synced folder, a different place for every hook), so a
/// key file would land there (#2251). By the XDG rule an `XDG_STATE_HOME` that is empty or not absolute is ignored;
/// when `HOME` is no better there is no place for the key, and the text of the error says so.
fn state_dir() -> Result<PathBuf, &'static str> {
    let absolute = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
    let base = std::env::var_os("XDG_STATE_HOME")
        .and_then(absolute)
        .or_else(|| {
            std::env::var_os("HOME")
                .and_then(absolute)
                .map(|h| h.join(".local/state"))
        })
        .ok_or(
            "there is no place for the key file: neither XDG_STATE_HOME nor HOME is an absolute path, and a key file \
             must not be made in the current directory; set HOME, or set KLATCH_KEY_DIR to an absolute directory",
        )?;
    Ok(base.join("klatch").join("keys"))
}

/// The key source for the store at `db`. `KLATCH_KEY_DIR` names a directory of key files: how an unattended worker
/// is keyed (the service manager or the parent hands over a path, never the key) and how the tests are. Otherwise
/// the operating-system keystore, with a key file as the stand-in where there is none.
pub fn key_home(db: &Path) -> KeyHome {
    let home = db.parent().unwrap_or(Path::new("."));
    let name = crate::keys::store_key_name(home);
    // A worker is handed the path of its key bundle and reads no keystore: its keys are the ones the launcher chose.
    if let Some(path) = std::env::var_os("KLATCH_IDENTITY_FILE") {
        return identity_home(Path::new(&path), name);
    }
    if let Some(dir) = std::env::var_os("KLATCH_KEY_DIR") {
        return plain_home(Box::new(crate::keys::FileKeys::new(Path::new(&dir))), name);
    }
    let dir = match state_dir() {
        Ok(dir) => dir,
        Err(why) => return no_state_dir_home(why.to_string(), name),
    };
    let (source, warning) = crate::keys::default_source(&dir, &name);
    KeyHome {
        source,
        name,
        warning,
    }
}

fn plain_home(source: Box<dyn KeySource>, name: String) -> KeyHome {
    KeyHome {
        source,
        name,
        warning: None,
    }
}

/// The keys of a worker that is handed the path of its key bundle (and reads no keystore): the ones the launcher chose.
fn identity_home(path: &Path, name: String) -> KeyHome {
    let source: Box<dyn KeySource> = match crate::keys::Bundle::read(path) {
        Ok(bundle) => Box::new(bundle.into_source(&name)),
        Err(e) => Box::new(BrokenKeys(e.to_string(), "key bundle")),
    };
    plain_home(source, name)
}

/// There is no place for a key file. The Linux keyring needs no directory, so it still answers; anything that would
/// write a key file refuses.
fn no_state_dir_home(why: String, name: String) -> KeyHome {
    #[cfg(target_os = "linux")]
    if let Some(s) = crate::keys::SecretService::detect(&name) {
        return plain_home(Box::new(s), name);
    }
    plain_home(Box::new(BrokenKeys(why, "key file")), name)
}

/// What stands in for the key source when it cannot be used (the key bundle is unreadable, there is no place for a
/// key file): every call says why. The second field is what `describe` answers.
struct BrokenKeys(String, &'static str);

impl KeySource for BrokenKeys {
    fn get(&self, _name: &str) -> Result<Option<Key>, crate::keys::Error> {
        Err(crate::keys::Error::Bad(self.0.clone()))
    }
    fn put(&self, _name: &str, _key: &Key) -> Result<(), crate::keys::Error> {
        Err(crate::keys::Error::Bad(self.0.clone()))
    }
    fn delete(&self, _name: &str) -> Result<(), crate::keys::Error> {
        Err(crate::keys::Error::Bad(self.0.clone()))
    }
    fn describe(&self) -> &'static str {
        self.1
    }
}

fn next_name(name: &str) -> String {
    format!("{name}-next")
}

/// A store file that holds data (an empty file is a database that was never written).
fn has_data(db: &Path) -> bool {
    std::fs::metadata(db).is_ok_and(|m| m.len() > 0)
}

/// Open the encrypted store at `db`: get its key (making one for a new store, never for an existing encrypted store
/// whose key is missing), convert a plaintext database first, and finish a rotation a crash interrupted.
pub fn open_store(db: &Path) -> Result<SqliteStore> {
    open_store_in(db, &key_home(db))
}

/// Make the key of a store that has none, as one step with making the store. The directory lock is taken before
/// anything is decided and, for a store that does not exist yet, handed back so the caller keeps it until the store
/// file exists. Without that, a process that looked before the key was made and checked the file after it was
/// made saw an encrypted store with no key and called it lost (#596). Many processes starting at once each make
/// no key of their own: the others wait here, look again, and find it.
fn make_key_under_lock(db: &Path, kh: &KeyHome) -> Result<(Key, bool, Option<std::fs::File>)> {
    let lock = crate::store::encrypt::lock_dir(db)?;
    // another process may have made both the key and the store while this one waited for the lock
    if let Some(k) = kh.source.get(&kh.name)? {
        return Ok((k, false, None));
    }
    if has_data(db) && !is_plaintext(db) {
        // a restore onto an empty machine that died after the store came but before its key was promoted (#2367)
        if let Some(next) = kh.source.get(&next_name(&kh.name))?
            && SqliteStore::open(db, &next).is_ok()
        {
            kh.source.put(&kh.name, &next)?;
            kh.source.delete(&next_name(&kh.name))?;
            return Ok((next, false, None));
        }
        bail!(
            "the store's key is missing from the {}; `klatch admin recover` restores it (it asks for the recovery code)",
            kh.source.describe()
        );
    }
    let key = crate::keys::create(kh.source.as_ref(), &kh.name)?.0;
    // A plaintext database is converted by `ensure_encrypted`, which takes this lock itself, so the lock is kept
    // only when the store file is about to be created fresh.
    let keep = (!db.exists()).then_some(lock);
    Ok((key, true, keep))
}

/// The environment variable that consents to converting a plaintext database found at the store path (#2245).
const MIGRATE_ENV: &str = "KLATCH_MIGRATE_PLAINTEXT";

/// The environment variable that consents to making a new, empty store where a key for it already exists (#2856).
const RECREATE_ENV: &str = "KLATCH_RECREATE_STORE";

fn migrating() -> bool {
    std::env::var_os(MIGRATE_ENV).is_some_and(|v| v == "1")
}

/// Whether the file at `db` is a plaintext database that nobody has agreed to convert.
fn needs_consent(db: &Path) -> bool {
    !migrating() && has_data(db) && is_plaintext(db)
}

/// A plaintext database at the store path is never adopted silently: anyone who can write the file (a synced folder,
/// a restored backup, another account) could plant forged rooms, policy or audit rows that klatch would then encrypt
/// under the real key and trust (#2245). Converting an old prototype store is a deliberate act: set
/// `KLATCH_MIGRATE_PLAINTEXT=1` for one command. A key that already exists for this store means an encrypted store
/// was here, so a plaintext file now is a replacement, and the message says so. An old store from before encryption
/// has no key yet, so the two shapes differ only in the wording; both need the consent.
fn refuse_unconsented_plaintext(db: &Path, kh: &KeyHome) -> Result<()> {
    if !needs_consent(db) {
        return Ok(());
    }
    let replaced = kh.source.get(&kh.name).ok().flatten().is_some();
    if replaced {
        bail!(
            "refusing to use the store: this store has an encryption key, so an encrypted store was here and the file has been replaced by a plaintext database; nothing was changed and no key was made. If you mean to adopt it, run one command with {MIGRATE_ENV}=1 (klatch keeps a backup next to it and says so); otherwise check who wrote that file"
        )
    }
    bail!(
        "refusing to use the store: the file is a plaintext database, not an encrypted klatch store; nothing was changed and no key was made. If this is an old klatch store you mean to upgrade, run one command with {MIGRATE_ENV}=1 (klatch keeps a backup next to it and says so); otherwise check who wrote that file"
    )
}

/// Before a consented conversion: copy the plaintext file next to the store (never over an earlier copy, mode 0600)
/// and tell the user, on stderr and with no terminal needed, what is about to happen and where the backup is.
fn backup_before_migration(db: &Path) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut copy = None;
    for n in 0..100u32 {
        let mut name = db.as_os_str().to_owned();
        name.push(format!(".plaintext-backup-{stamp}-{n}"));
        let path = PathBuf::from(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(f) => {
                copy = Some((f, path));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => bail!(
                "could not make the backup before converting the store: {}",
                crate::domain::shown(e.to_string())
            ),
        }
    }
    let Some((mut f, path)) = copy else {
        bail!("could not choose a backup name before converting the store");
    };
    f.write_all(&std::fs::read(db)?)?;
    f.sync_all()?;
    eprintln!(
        "klatch: converting the plaintext database at the store path to an encrypted store ({MIGRATE_ENV}=1). The plaintext original is kept as {}, readable by you only; check the store, then delete it",
        crate::domain::shown_path(&path)
    );
    Ok(())
}

/// A store file that is missing while its key exists was deleted or lost (a sync that dropped it, a cleaned
/// directory), and a fresh empty store under the old key would hide that: rooms, grants, revocations and audit rows
/// would be gone with no word (#2856). Refuse unless `KLATCH_RECREATE_STORE=1` asks for it. The directory lock is
/// taken before the final look, so a process that is making key and store together (#596) is waited for.
///
/// When the recreate is asked for and the file is still missing under that lock, the lock is returned: the caller
/// makes the store while holding it and then forgets the kept generation of the lost store (#2996). With a store
/// present nothing is returned, so the variable alone never resets the older-copy check.
fn refuse_unasked_new_store(db: &Path) -> Result<Option<std::fs::File>> {
    if db.exists() {
        return Ok(None);
    }
    let lock = lock_store_dir(db)?;
    if db.exists() {
        return Ok(None);
    }
    if std::env::var_os(RECREATE_ENV).is_some_and(|v| v == "1") {
        return Ok(lock);
    }
    bail!(
        "the store file {} is missing, but its key exists, so a store was here and has been deleted or lost; nothing was made. Restore the file from a backup, or run `klatch doctor` for what else to check; if you mean to start empty under this key, run one command with {RECREATE_ENV}=1",
        crate::domain::shown_path(db)
    )
}

fn open_store_in(db: &Path, kh: &KeyHome) -> Result<SqliteStore> {
    open_store_accepting(db, kh, accepting_rollback())
}

/// The environment variable that consents to opening an older copy of the store, once (#2868).
const ACCEPT_ROLLBACK_ENV: &str = "KLATCH_ACCEPT_OLDER_STORE";

fn accepting_rollback() -> bool {
    std::env::var_os(ACCEPT_ROLLBACK_ENV).is_some_and(|v| v == "1")
}

/// The file that holds the store's generation, beside the key files (`<key name>.gen`, never a `.key` file, so a tool
/// that counts keys is unaffected). `None` when the key source keeps no files (a worker's key bundle).
fn generation_file(kh: &KeyHome) -> Option<PathBuf> {
    let dir = kh.source.counter_dir()?;
    Some(dir.join(format!("{}.gen", kh.name)))
}

/// The generation kept outside the store; `None` when none was kept or it cannot be read.
fn outside_generation(kh: &KeyHome) -> Option<u64> {
    let text = std::fs::read_to_string(generation_file(kh)?).ok()?;
    text.trim().parse().ok()
}

/// The generation kept beside the key of the store at `db`, for `klatch doctor` (#2868).
pub fn recorded_generation(db: &Path) -> Option<u64> {
    outside_generation(&key_home(db))
}

/// The exclusive lock on the directory of the kept number, held from reading it to replacing or removing it, so one
/// writer's compare cannot be overtaken by another's replace (#2937). On the directory itself: no file is added.
fn lock_counter_dir(file: &Path) -> std::io::Result<std::fs::File> {
    let dir = file.parent().ok_or(std::io::ErrorKind::NotFound)?;
    let dir = std::fs::File::open(dir)?;
    dir.lock()?;
    Ok(dir)
}

/// Whether writing `n` to `file` would raise what it holds: nothing, or something that is not a number, counts as
/// zero. A file that cannot be read may hold a higher number, so it is an error and is left alone.
fn raises_kept_number(file: &Path, n: u64) -> std::io::Result<bool> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(std::str::from_utf8(&bytes)
            .ok()
            .and_then(|t| t.trim().parse::<u64>().ok())
            .is_none_or(|kept| n > kept)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

/// Keep `n` beside the key, in a file only this user can read, replaced whole and only by a higher number (#2937).
fn write_kept_number(file: &Path, n: u64) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _held = lock_counter_dir(file)?;
    if !raises_kept_number(file, n)? {
        return Ok(());
    }
    // one name per process is enough: only the holder of the lock writes it
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(n.to_string().as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, file))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

/// Keep `n`, or say why it could not be kept. The act is already committed, so this is a warning and never an error:
/// a caller that saw one would do the act again.
fn keep_or_warning(file: &Path, n: u64) -> Option<String> {
    let e = write_kept_number(file, n).err()?;
    Some(format!(
        "klatch: warning: the change is recorded, but the count of administrative acts could not be kept in {} ({e}); until it can, an older copy of the store could be accepted",
        crate::domain::shown_path(file)
    ))
}

/// Keep `n` beside the key of `kh`; a source with no directory for it (a worker's key bundle) keeps none.
fn keep_outside_generation(kh: &KeyHome, n: u64) {
    if let Some(w) = generation_file(kh).and_then(|f| keep_or_warning(&f, n)) {
        eprintln!("{w}");
    }
}

/// Forget the generation kept beside the key: the store was replaced on purpose (`klatch admin restore`, or a
/// recreate under `KLATCH_RECREATE_STORE=1`, #2996), so the number of the file it replaced no longer describes it.
/// `store_dir` is the store directory lock the caller still holds. `KLATCH_KEY_DIR` may name that same directory, and
/// then it is this lock already: a second one on another open file would wait for the first for ever.
fn forget_generation_file(kh: &KeyHome, store_dir: &std::fs::File) {
    if let Some(file) = generation_file(kh) {
        // the lock keeps a writer that already compared from putting the old number back; without it, still remove
        let _held = (!is_parent_of(store_dir, &file)).then(|| lock_counter_dir(&file));
        let _ = std::fs::remove_file(file);
    }
}

/// Whether `file` is in the directory that `dir` has open.
fn is_parent_of(dir: &std::fs::File, file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |m: &std::fs::Metadata| (m.dev(), m.ino());
    let parent = file.parent().and_then(|p| std::fs::metadata(p).ok());
    matches!((dir.metadata().ok(), parent), (Some(a), Some(b)) if id(&a) == id(&b))
}

/// An older copy of the store under the same key (a sync history, a backup restored over the file) holds fewer
/// recorded acts than the counter kept beside the key, so revocations, removed grants, the admin verifier and audit
/// rows would roll back with no word (#2868). Refuse unless `KLATCH_ACCEPT_OLDER_STORE=1`; then the store is brought
/// level with the counter, never the counter down to the store. A store that is ahead moves the counter up.
///
/// The kept number is read first, the store's count second (#2934). Every kept number was read from a committed count,
/// and the count only rises, so a count read afterwards is below it only when the file really is older. The other way
/// round, an act committed and recorded by other processes between the two reads looked like a rollback.
fn check_generation(store: &SqliteStore, kh: &KeyHome, accept: bool) -> Result<()> {
    let outside = outside_generation(kh);
    let inside = store.generation()?;
    match outside {
        Some(o) if inside < o => {
            if !accept {
                bail!(
                    "refusing to use the store: it is an older copy (it has recorded {inside} administrative acts, the key's record says {o}), so revocations, grants and audit rows after that point are missing. Restore the newer file, or run `klatch doctor`; if you mean to use this copy, run one command with {ACCEPT_ROLLBACK_ENV}=1"
                );
            }
            store.raise_generation_to(o)?;
        }
        _ if inside > outside.unwrap_or(0) => keep_outside_generation(kh, inside),
        _ => {}
    }
    Ok(())
}

fn open_store_accepting(db: &Path, kh: &KeyHome, accept: bool) -> Result<SqliteStore> {
    let store = open_store_unchecked(db, kh)?;
    check_generation(&store, kh, accept)?;
    // the number is kept as each act commits, not only at the next open (#2977)
    if let Some(file) = generation_file(kh) {
        store.on_generation_commit(move |n| {
            if let Some(w) = keep_or_warning(&file, n) {
                eprintln!("{w}");
            }
        });
    }
    Ok(store)
}

fn open_store_unchecked(db: &Path, kh: &KeyHome) -> Result<SqliteStore> {
    refuse_unconsented_plaintext(db, kh)?;
    let (key, created, guard) = match kh.source.get(&kh.name)? {
        Some(k) => (k, false, refuse_unasked_new_store(db)?),
        None => make_key_under_lock(db, kh)?,
    };
    // `ensure_encrypted` locks the directory itself, and there is nothing to convert in a store made just now
    if guard.is_none() {
        convert_if_plaintext(db, &key)?;
    }
    // A key rotation holds the directory lock from its first step to its last (#629), so the key is read again and the
    // store opened under that lock: a key read before it was taken may be the old one, and an open that overlapped a
    // rotation would fail blaming the file. A process that already holds the lock (a new store) just goes on.
    let store = match guard {
        Some(held) => {
            let store = open_keyed(db, kh, key)?;
            // only now that the store is made, and before openers can look
            if created {
                // the key was made just now too: a number left by a store and key that are gone is not forgotten,
                // the new store starts from it, so their copies stay older than it (#3000)
                if let Some(n) = outside_generation(kh) {
                    store.raise_generation_to(n)?;
                }
            } else {
                // a recreated store (a key was there already)
                forget_generation_file(kh, &held);
            }
            store
        }
        None => open_beside_rotation(db, kh, key)?,
    };
    tell_on_terminal(kh, created);
    Ok(store)
}

/// Convert an old plaintext store, when the person agreed to it.
fn convert_if_plaintext(db: &Path, key: &Key) -> Result<()> {
    if has_data(db) && is_plaintext(db) {
        // before the backup: a conversion that cannot finish must not leave a plaintext copy per attempt (#2363)
        crate::store::encrypt::check_old_name(db)?;
    }
    // The consent is judged again under the directory lock, with the backup made there, so a plaintext file that
    // appears after the check above is refused, not adopted (#2856).
    let backup = || {
        backup_before_migration(db)
            .map_err(|e| crate::domain::Error::Backend(crate::domain::shown(e.to_string())))
    };
    let consent: Option<&dyn Fn() -> crate::domain::Result<()>> = migrating().then_some(&backup);
    crate::store::encrypt::ensure_encrypted_consenting(db, key, consent)?;
    Ok(())
}

/// What a person at a terminal is told when a key was made, and any warning about where it is kept.
fn tell_on_terminal(kh: &KeyHome, created: bool) {
    if !std::io::stderr().is_terminal() {
        return;
    }
    if created {
        eprintln!(
            "klatch: made an encryption key for this store in the {}; `klatch admin recovery` shows the code that restores it",
            kh.source.describe()
        );
    }
    if let Some(w) = kh.warning.as_ref() {
        eprintln!("klatch: {w}");
    }
}

/// Open under the shared directory lock: a rotation (exclusive) is kept out, but openers do not queue behind each
/// other, which the exclusive lock made them do. Only when the plain open fails, which is how a rotation that died
/// half way shows itself, is the lock made exclusive for `open_keyed` to repair the key.
fn open_beside_rotation(db: &Path, kh: &KeyHome, key: Key) -> Result<SqliteStore> {
    let dir = db.parent().filter(|d| !d.as_os_str().is_empty());
    if dir.is_some_and(|d| !d.exists()) {
        return open_keyed(db, kh, key);
    }
    let shared = crate::store::encrypt::lock_dir_shared(db)?;
    let key = kh.source.get(&kh.name)?.unwrap_or(key);
    if let Ok(store) = SqliteStore::open(db, &key) {
        return Ok(store);
    }
    drop(shared);
    let _exclusive = crate::store::encrypt::lock_dir(db)?;
    let key = kh.source.get(&kh.name)?.unwrap_or(key);
    open_keyed(db, kh, key)
}

/// The store directory lock, or none when the directory does not exist yet (nothing can be rotating there).
fn lock_store_dir(db: &Path) -> Result<Option<std::fs::File>> {
    let dir = db.parent().filter(|d| !d.as_os_str().is_empty());
    if dir.is_some_and(|d| !d.exists()) {
        return Ok(None);
    }
    Ok(Some(crate::store::encrypt::lock_dir(db)?))
}

/// Open the store with `key`. The caller holds the directory lock.
fn open_keyed(db: &Path, kh: &KeyHome, key: Key) -> Result<SqliteStore> {
    match SqliteStore::open(db, &key) {
        Ok(s) => Ok(s),
        Err(first) => {
            // a rotation that died after the database was re-keyed but before the key was promoted
            match kh.source.get(&next_name(&kh.name))? {
                Some(next) if next != key => {
                    let s = SqliteStore::open(db, &next).map_err(|_| first)?;
                    kh.source.put(&kh.name, &next)?;
                    kh.source.delete(&next_name(&kh.name))?;
                    Ok(s)
                }
                _ => Err(first.into()),
            }
        }
    }
}

/// The current key, if there is one (for showing its recovery code).
pub fn current_key(db: &Path) -> Result<Option<Key>> {
    let kh = key_home(db);
    Ok(kh.source.get(&kh.name)?)
}

/// True unless an encrypted store with data exists that `key` fails to open.
fn opens_existing_store(db: &Path, key: &Key) -> bool {
    !has_data(db) || is_plaintext(db) || SqliteStore::open(db, key).is_ok()
}

/// Why there is no encrypted store at `db` that a recovery code could be checked against, when there is none: no
/// file, an empty one or a plaintext database. A file that cannot be looked at is not one of these (#2367).
pub fn nothing_to_check_a_code_against(db: &Path) -> Option<&'static str> {
    match std::fs::metadata(db) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some("there is no store file"),
        Ok(m) if m.len() == 0 => Some("the file there is empty"),
        Ok(_) if is_plaintext(db) => Some("the file there is a plaintext database"),
        _ => None,
    }
}

/// Whether an ENCRYPTED store file exists that `key` opens. False for no file, an empty or plaintext one, and a
/// key that fails: the proof by a recovery code (`proof::recovery_proof_for_recover`) needs a real store to check
/// the code against, so a missing store never makes any code good.
pub fn opens_encrypted_store(db: &Path, key: &Key) -> bool {
    db.exists()
        && nothing_to_check_a_code_against(db).is_none()
        && SqliteStore::open(db, key).is_ok()
}

/// Whether this is the empty machine of #2367: no key for the store at `db`, and nothing at its path (no file, not
/// even an empty one or a link). Only there may a restore bring a store and its key together. A keystore that cannot
/// say whether there is a key is not "no key".
pub fn is_empty_machine(db: &Path) -> bool {
    is_empty_machine_in(db, &key_home(db))
}

fn is_empty_machine_in(db: &Path, kh: &KeyHome) -> bool {
    matches!(kh.source.get(&kh.name), Ok(None))
        && matches!(std::fs::symlink_metadata(db), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// `klatch admin restore` over a store: swap the backup in and forget the number kept for the replaced file.
pub fn restore_backup(
    db: &Path,
    backup: &Path,
    key: &Key,
) -> Result<crate::store::encrypt::Replaced> {
    restore_backup_in(db, &key_home(db), backup, key)
}

fn restore_backup_in(
    db: &Path,
    kh: &KeyHome,
    backup: &Path,
    key: &Key,
) -> Result<crate::store::encrypt::Replaced> {
    let forget = |held: &std::fs::File| forget_generation_file(kh, held);
    Ok(crate::store::encrypt::restore_backup(
        db, backup, key, &forget,
    )?)
}

/// Bring the backup at `backup` and its `key` in together, where there is no store and no key (#2367). Nothing is
/// replaced: a store, a link, a log of a store, or a key already there refuses it, with nothing changed. The
/// order of the writes, which survives a death at any instant, is that of `restore_backup_onto_nothing`.
pub fn install_backup_and_key(db: &Path, backup: &Path, key: &Key) -> Result<()> {
    install_backup_and_key_in(db, &key_home(db), backup, key)
}

fn install_backup_and_key_in(db: &Path, kh: &KeyHome, backup: &Path, key: &Key) -> Result<()> {
    // a new machine may not have the directory yet
    if let Some(dir) = db.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let next = next_name(&kh.name);
    let pending = || -> Result<()> {
        // looked at again under the directory lock: a key made meanwhile is not replaced
        if kh.source.get(&kh.name)?.is_some() {
            bail!("a key for this store appeared meanwhile; nothing was restored");
        }
        kh.source.put(&next, key)?;
        Ok(())
    };
    let undo = || {
        let _ = kh.source.delete(&next);
    };
    let promote = || -> Result<()> {
        kh.source.put(&kh.name, key)?;
        kh.source.delete(&next)?;
        Ok(())
    };
    let forget = |held: &std::fs::File| forget_generation_file(kh, held);
    crate::store::encrypt::restore_backup_onto_nothing(
        db, backup, key, &pending, &undo, &promote, &forget,
    )?;
    Ok(())
}

/// Put `key` in as the store's key, after checking that it opens the store when one exists.
pub fn restore_key(db: &Path, key: &Key) -> Result<()> {
    let kh = key_home(db);
    if !opens_existing_store(db, key) {
        bail!("that recovery code does not open this store; nothing was changed");
    }
    if let Some(existing) = kh.source.get(&kh.name)?
        && existing != *key
    {
        bail!(
            "this store already has a different key; use `klatch admin rotate-key` to change it, or remove the old key from the {} first",
            kh.source.describe()
        );
    }
    kh.source.put(&kh.name, key)?;
    Ok(())
}

/// Re-encrypt the store and every archive file under a new key and make that the stored key. The whole rotation runs
/// under the store directory lock (#629), so a second rotation or any process opening the store waits for it. The
/// order survives a crash at any step (#628): the archives are checked first and the rotation refused, nothing
/// changed, if one opens with neither key; the new key is stored under a second name; each archive is re-keyed
/// through a temp file (so at every moment each holds a whole archive under one of the two keys); the store is
/// re-keyed; then the new key takes the main name and the second one goes. `open_store` finishes a run that died
/// after the store was re-keyed, and a repeated `rotate-key` finishes one that died before: it reuses the stored
/// second key and skips the archives already moved. Returns the new key.
pub fn rotate_key(db: &Path) -> Result<Key> {
    rotate_key_in(db, &key_home(db))
}

fn rotate_key_in(db: &Path, kh: &KeyHome) -> Result<Key> {
    // makes the key of a new store, converts a plaintext one; takes and drops the lock itself
    drop(open_store_in(db, kh)?);
    let _lock = lock_store_dir(db)?;
    let current = kh
        .source
        .get(&kh.name)?
        .ok_or_else(|| anyhow::anyhow!("this store has no key to rotate"))?;
    let store = open_keyed(db, kh, current)?;
    // open_keyed may have finished an earlier rotation, so the main key is read once more
    let old = kh
        .source
        .get(&kh.name)?
        .ok_or_else(|| anyhow::anyhow!("this store has no key to rotate"))?;
    let archives = db.with_file_name("archive");
    let next = kh.source.get(&next_name(&kh.name))?.filter(|n| *n != old);
    let new = match next {
        Some(n) => n,
        None => Key::generate().map_err(|e| anyhow::anyhow!("no random source: {e}"))?,
    };
    crate::store::archives_to_rekey(&archives, &old, &new)?;
    kh.source.put(&next_name(&kh.name), &new)?;
    crate::store::rekey_archives(&archives, &old, &new)?;
    store.rekey(&new)?;
    kh.source.put(&kh.name, &new)?;
    kh.source.delete(&next_name(&kh.name))?;
    // An install that predates the key file may still hold the old key in its older keystore (the login Keychain). The
    // rotation is done and must not be undone by a stuck keystore, so a failure is said, not returned (#2250).
    if kh.source.retire_older_copies(&kh.name).is_err() {
        eprintln!(
            "{}",
            retire_failure_warning(kh.source.older_copy_place(), &kh.name)
        );
    }
    Ok(new)
}

/// The line said when the old key could not be removed from `place` (`KeySource::older_copy_place`). On macOS the
/// place is the login Keychain and the text is the one #2250 fixed; elsewhere it names the key store that applies
/// (#2734). `name` is the key name `store_key_name` makes, never text of a caller; `place` is a fixed phrase.
fn retire_failure_warning(place: &str, name: &str) -> String {
    if place == "login Keychain" {
        return format!(
            "klatch: the store is under the new key, but the old key could not be removed from the older keystore: delete the login Keychain item (service klatch, account {name}) by hand"
        );
    }
    format!(
        "klatch: the store is under the new key, but the old key could not be removed from the {place}: delete the key named {name} from it by hand"
    )
}

/// After `admin archive` wrote `files` under `used`, the key it read at the start: if a rotation finished in the
/// meantime, that rotation never saw these files and the store is under a newer key, so move them to it. Under the
/// directory lock, so a rotation in progress finishes first, and one that starts later finds the files itself.
pub fn settle_archive_keys(db: &Path, kh: &KeyHome, used: &Key, files: &[PathBuf]) -> Result<()> {
    let _lock = lock_store_dir(db)?;
    let Some(current) = kh.source.get(&kh.name)? else {
        return Ok(());
    };
    if current == *used {
        return Ok(());
    }
    for f in files {
        crate::store::rekey_archives_in(f, used, &current)?;
    }
    Ok(())
}

/// The keys of `labels` this store has in its key source; a label with no key there is not held. A label whose
/// rotation died after moving the store is repaired first (`repair_label_key`).
pub fn label_ring(db: &Path, labels: &[String]) -> Result<crate::keys::LabelKeys> {
    label_ring_in(db, &key_home(db), labels)
}

fn label_ring_in(db: &Path, kh: &KeyHome, labels: &[String]) -> Result<crate::keys::LabelKeys> {
    for label in labels {
        label_rotation::repair_label_key(db, kh, label);
    }
    let names: Vec<&str> = labels.iter().map(String::as_str).collect();
    Ok(crate::keys::LabelKeys::load(
        kh.source.as_ref(),
        &kh.name,
        &names,
    )?)
}

/// Make the key of a sealed label if there is none. Returns whether one was made. Under the directory lock, so two
/// processes sealing at once make one key.
pub fn ensure_label_key(db: &Path, label: &str) -> Result<bool> {
    let kh = key_home(db);
    let name = crate::keys::label_key_name(&kh.name, label);
    let _lock = crate::store::encrypt::lock_dir(db)?;
    if kh.source.get(&name)?.is_some() {
        return Ok(false);
    }
    crate::keys::create(kh.source.as_ref(), &name)?;
    Ok(true)
}

/// The key of a sealed label, for showing its recovery code.
pub fn label_key(db: &Path, label: &str) -> Result<Option<Key>> {
    let kh = key_home(db);
    Ok(kh
        .source
        .get(&crate::keys::label_key_name(&kh.name, label))?)
}

mod label_rotation;
pub use label_rotation::{rotate_label_key, wrap_label_archives};
mod label_recovery;
pub use label_recovery::restore_label_key;

#[cfg(test)]
mod adoption_tests;
#[cfg(test)]
mod generation_tests;
#[cfg(test)]
mod install_backup_tests;
#[cfg(test)]
mod label_recovery_tests;
#[cfg(test)]
mod label_rotation_tests;
#[cfg(test)]
mod survivor_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Condvar, Mutex};

    type Gate = Arc<(Mutex<(bool, bool)>, Condvar)>; // (started, released)

    fn signal_and_wait(state: &Gate) {
        let (m, cv) = &**state;
        let mut g = m.lock().unwrap();
        g.0 = true;
        cv.notify_all();
        let _ = cv
            .wait_timeout_while(g, std::time::Duration::from_secs(20), |g| !g.1)
            .unwrap();
    }

    /// Bounded: when the other thread fails before it gets to the gate (a broken key source, #2918), the test
    /// fails instead of waiting for ever.
    fn wait_started(state: &Gate) {
        let (m, cv) = &**state;
        let (g, waited) = cv
            .wait_timeout_while(m.lock().unwrap(), std::time::Duration::from_secs(30), |g| {
                !g.0
            })
            .unwrap();
        let timed_out = waited.timed_out();
        drop(g);
        assert!(!timed_out, "the other thread never reached the gate");
    }

    fn release(state: &Gate) {
        let (m, cv) = &**state;
        m.lock().unwrap().1 = true;
        cv.notify_all();
    }

    /// A file key source whose first `get` reports what it found and then stalls until told to go: the moment in
    /// #596 when one process has looked and found no key while another makes the key and the store.
    struct Stalled {
        inner: crate::keys::FileKeys,
        state: Gate, // (first get done, released)
        first: std::sync::atomic::AtomicBool,
    }

    impl KeySource for Stalled {
        fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
            let found = self.inner.get(name)?;
            if !self.first.swap(true, std::sync::atomic::Ordering::SeqCst) {
                signal_and_wait(&self.state);
            }
            Ok(found)
        }
        fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
            self.inner.put(name, key)
        }
        fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
            self.inner.delete(name)
        }
        fn describe(&self) -> &'static str {
            "file"
        }
    }

    fn home(source: Box<dyn KeySource>) -> KeyHome {
        KeyHome {
            source,
            name: "store-test".into(),
            warning: None,
        }
    }

    fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
        crate::store::test_dir::TestDir::new(&format!("custody-{tag}"))
    }

    #[test]
    fn a_process_that_looked_before_the_key_was_made_still_opens_the_new_store() {
        let d = scratch("race");
        let db = d.join("klatch.db");
        let state = Arc::new((Mutex::new((false, false)), Condvar::new()));
        let late = {
            let (db, keys, state) = (db.clone(), d.join("keys"), state.clone());
            std::thread::spawn(move || {
                let src = Stalled {
                    inner: crate::keys::FileKeys::new(&keys),
                    state,
                    first: false.into(),
                };
                open_store_in(&db, &home(Box::new(src))).map(|_| ())
            })
        };
        // wait until the late process has looked and found no key
        wait_started(&state);
        let keys = crate::keys::FileKeys::new(&d.join("keys"));
        open_store_in(&db, &home(Box::new(keys))).unwrap();
        release(&state);
        let r = late.join().unwrap();
        assert!(r.is_ok(), "{:?}", r.err());
    }

    #[test]
    fn an_encrypted_store_without_a_key_still_says_how_to_recover() {
        let d = scratch("lost");
        let db = d.join("klatch.db");
        let keys = crate::keys::FileKeys::new(&d.join("keys"));
        open_store_in(&db, &home(Box::new(keys))).unwrap();
        std::fs::remove_dir_all(d.join("keys")).unwrap();
        let keys = crate::keys::FileKeys::new(&d.join("keys"));
        let err = open_store_in(&db, &home(Box::new(keys)))
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("admin recover"), "{err}");
    }

    fn file_home(d: &Path) -> KeyHome {
        home(Box::new(crate::keys::FileKeys::new(&d.join("keys"))))
    }

    /// A store in `d` with one archive file of an old message, made under the store's current key.
    fn store_with_archive(d: &Path) -> PathBuf {
        let db = d.join("klatch.db");
        let kh = file_home(d);
        let store = open_store_in(&db, &kh).unwrap();
        let key = kh.source.get(&kh.name).unwrap().unwrap();
        crate::store::MessageStore::join(&store, "r", "alice", 1).unwrap();
        let seat = crate::store::Seat::new("r", "alice");
        crate::store::MessageStore::post(&store, seat, "old words", 10).unwrap();
        let dir = d.join("archive");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("r-100.db");
        store.archive_before("r", 500, &file, &key).unwrap();
        file
    }

    #[test]
    fn rotating_the_key_moves_the_archives_to_the_new_key_so_they_still_restore() {
        let d = scratch("rot-archive");
        let file = store_with_archive(&d);
        let kh = file_home(&d);
        let new = rotate_key_in(&d.join("klatch.db"), &kh).unwrap();
        let listed = crate::store::list_archives(&d.join("archive"), &new).unwrap();
        assert!(
            matches!(listed[0].state, crate::store::ArchiveState::Ok { .. }),
            "{:?}",
            listed[0].state
        );
        let store = open_store_in(&d.join("klatch.db"), &kh).unwrap();
        assert_eq!(store.restore_archive(&file, &new).unwrap(), 1);
    }

    #[test]
    fn rotating_with_an_archive_that_does_not_open_refuses_and_changes_nothing() {
        let d = scratch("rot-refuse");
        let file = store_with_archive(&d);
        std::fs::copy(&file, file.with_file_name("r-200.db")).unwrap();
        let strange = Key::generate().unwrap();
        let old = file_home(&d).source.get("store-test").unwrap().unwrap();
        crate::store::rekey_archives(&d.join("archive"), &old, &strange).unwrap();
        // both files are now under a third key: neither the current nor a new key opens them
        let kh = file_home(&d);
        let err = rotate_key_in(&d.join("klatch.db"), &kh)
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.contains("r-100.db") && err.contains("not changed"),
            "{err}"
        );
        let still = kh.source.get("store-test").unwrap().unwrap();
        assert!(still == old, "the store key changed");
        assert!(kh.source.get("store-test-next").unwrap().is_none());
        assert!(open_store_in(&d.join("klatch.db"), &kh).is_ok());
    }

    /// A key source that, when the rotation stores its new key, says so and then waits to be released: the rotation
    /// is then in the middle of its work, holding whatever it holds.
    struct HoldRotation {
        inner: crate::keys::FileKeys,
        state: Gate, // (rotation started, released)
    }

    impl KeySource for HoldRotation {
        fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
            self.inner.get(name)
        }
        fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
            self.inner.put(name, key)?;
            if name.ends_with("-next") {
                signal_and_wait(&self.state);
            }
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
            self.inner.delete(name)
        }
        fn describe(&self) -> &'static str {
            "file"
        }
    }

    /// Start a rotation that stops half way (new key stored, store not yet re-keyed). Returns the thread and the
    /// switch that lets it go on.
    fn rotation_held_half_way(d: &Path) -> (std::thread::JoinHandle<Result<Key>>, Gate) {
        let state = Arc::new((Mutex::new((false, false)), Condvar::new()));
        let t = {
            let (db, keys, state) = (d.join("klatch.db"), d.join("keys"), state.clone());
            std::thread::spawn(move || {
                let src = HoldRotation {
                    inner: crate::keys::FileKeys::new(&keys),
                    state,
                };
                rotate_key_in(&db, &home(Box::new(src)))
            })
        };
        wait_started(&state);
        (t, state)
    }

    #[test]
    fn a_process_that_opens_during_a_rotation_waits_for_it_and_then_opens_with_the_new_key() {
        let d = scratch("rot-open");
        store_with_archive(&d);
        let (rotation, state) = rotation_held_half_way(&d);
        let (tx, rx) = std::sync::mpsc::channel();
        let opener = {
            let d = d.to_path_buf();
            std::thread::spawn(move || {
                let r = open_store_in(&d.join("klatch.db"), &file_home(&d)).map(|_| ());
                let _ = tx.send(());
                r
            })
        };
        // the opener must not get through while the rotation holds the store
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(400))
                .is_err(),
            "an opener got through in the middle of a rotation"
        );
        release(&state);
        let new = rotation.join().unwrap().unwrap();
        let r = opener.join().unwrap();
        assert!(r.is_ok(), "{:?}", r.err());
        let now = file_home(&d).source.get("store-test").unwrap().unwrap();
        assert!(now == new);
    }

    #[test]
    fn an_archive_written_under_a_key_that_rotated_meanwhile_is_moved_to_the_current_key() {
        let d = scratch("rot-stale-archive");
        let first = store_with_archive(&d);
        let kh = file_home(&d);
        let used = kh.source.get("store-test").unwrap().unwrap();
        let current = rotate_key_in(&d.join("klatch.db"), &kh).unwrap();
        // an archiver that read the key before the rotation finishes its file after it
        let store = open_store_in(&d.join("klatch.db"), &kh).unwrap();
        crate::store::MessageStore::post(
            &store,
            crate::store::Seat::new("r", "alice"),
            "later old",
            20,
        )
        .unwrap();
        let late = d.join("archive").join("r-200.db");
        store.archive_before("r", 500, &late, &used).unwrap();
        settle_archive_keys(
            &d.join("klatch.db"),
            &kh,
            &used,
            std::slice::from_ref(&late),
        )
        .unwrap();
        let listed = crate::store::list_archives(&d.join("archive"), &current).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(
            listed
                .iter()
                .all(|a| matches!(a.state, crate::store::ArchiveState::Ok { .. })),
            "{listed:?}"
        );
        let _ = first;
    }

    #[test]
    fn a_second_rotation_waits_for_the_first_and_both_finish_with_a_store_that_opens() {
        let d = scratch("rot-two");
        store_with_archive(&d);
        let (first, state) = rotation_held_half_way(&d);
        let second = {
            let d = d.to_path_buf();
            std::thread::spawn(move || rotate_key_in(&d.join("klatch.db"), &file_home(&d)))
        };
        release(&state);
        first.join().unwrap().unwrap();
        let last = second.join().unwrap().unwrap();
        let kh = file_home(&d);
        let now = kh.source.get("store-test").unwrap().unwrap();
        assert!(now == last, "the stored key is not the last rotation's");
        assert!(kh.source.get("store-test-next").unwrap().is_none());
        assert!(open_store_in(&d.join("klatch.db"), &kh).is_ok());
    }

    #[test]
    fn opens_do_not_wait_for_each_other() {
        // only a rotation needs the store alone; fifty workers starting at once queued behind one exclusive lock and
        // the median post went from 26 ms to 170 ms. Another opener's (shared) lock must not hold an open back.
        let d = scratch("open-shared");
        store_with_archive(&d);
        let other_opener = crate::store::encrypt::lock_dir_shared(&d.join("klatch.db")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let opener = {
            let d = d.to_path_buf();
            std::thread::spawn(move || {
                let r = open_store_in(&d.join("klatch.db"), &file_home(&d)).map(|_| ());
                let _ = tx.send(());
                r
            })
        };
        let got_through = rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok();
        drop(other_opener);
        assert!(opener.join().unwrap().is_ok());
        assert!(got_through, "an open waited for another open");
    }

    #[test]
    fn a_process_that_read_the_old_key_before_a_rotation_still_opens_afterwards() {
        let d = scratch("rot-stale");
        store_with_archive(&d);
        let state = Arc::new((Mutex::new((false, false)), Condvar::new()));
        let late = {
            let (d, state) = (d.to_path_buf(), state.clone());
            std::thread::spawn(move || {
                let src = Stalled {
                    inner: crate::keys::FileKeys::new(&d.join("keys")),
                    state,
                    first: false.into(),
                };
                open_store_in(&d.join("klatch.db"), &home(Box::new(src))).map(|_| ())
            })
        };
        wait_started(&state);
        rotate_key_in(&d.join("klatch.db"), &file_home(&d)).unwrap();
        release(&state);
        let r = late.join().unwrap();
        assert!(r.is_ok(), "{:?}", r.err());
    }
}

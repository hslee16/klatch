//! The store checks: where the store is and whether its key can be read, the archive files beside it, and the
//! permission modes the hooks recorded for its members.

use super::{Report, Status};
use klatch::domain::shown_path;
use klatch::keys::Key;
use klatch::sync::within;
use std::path::{Path, PathBuf};

/// How long the keystore may take to answer before it is reported as stuck.
const KEYSTORE_PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);

/// The store path as every other command computes it, but without creating the directory.
fn store_path(home: Option<&Path>) -> Option<PathBuf> {
    match std::env::var_os("KLATCH_HOME") {
        Some(p) => Some(PathBuf::from(p).join("rooms.db")),
        None => home.map(|h| h.join(".klatch").join("rooms.db")),
    }
}

/// The store key, asked for on a thread with a time limit; `None` when it is missing, unreadable or slow.
fn key_within_patience(db: &Path) -> Option<Key> {
    let asked = db.to_path_buf();
    within(KEYSTORE_PATIENCE, move || {
        klatch::member::custody::current_key(&asked).ok().flatten()
    })
    .flatten()
}

/// What the keystore says about the store key: its warning, and whether the key exists or why it could not be read.
type KeyProbe = (Option<String>, Result<KeyState, String>);

/// Whether the store key exists, and if it does, whether it opens the store (#1585), and if not whether the key is
/// at fault (#1701).
pub(super) enum KeyState {
    Missing,
    /// The key opens the store, which has this schema version (#2386).
    Opens(i64),
    /// The key exists but the store could not be opened for another reason (permissions, a lock, a damaged file): the
    /// reason, never the key.
    DoesNotOpen(String),
    /// SQLite said "not a database": this key is the wrong one for the file, or the file is no encrypted store.
    WrongKey(String),
}

/// Asked on a thread with a time limit; brought back is whether a key exists and whether it opens the store, never
/// the key itself.
fn probe_key(db: &Path) -> Option<KeyProbe> {
    let asked = db.to_path_buf();
    within(KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::key_home(&asked);
        let found = key
            .source
            .get(&key.name)
            .map(|k| match k {
                None => KeyState::Missing,
                Some(k) => match try_store(&asked, &k) {
                    Ok(schema) => KeyState::Opens(schema),
                    Err(e) if klatch::store::SqliteStore::is_wrong_key_error(&e) => {
                        KeyState::WrongKey(e.to_string())
                    }
                    Err(e) => KeyState::DoesNotOpen(e.to_string()),
                },
            })
            .map_err(|e| e.to_string());
        (key.warning.clone(), found)
    })
}

/// The schema version of the store opened read-only with `key`. A store of a schema this klatch knows must also answer
/// one lookup; a newer one is not asked, because its tables may not be the ones this klatch knows (#2386).
fn try_store(db: &Path, key: &Key) -> klatch::domain::Result<i64> {
    let schema = klatch::store::SqliteStore::read_schema_version(db, key)?;
    if schema <= klatch::store::SCHEMA_VERSION {
        klatch::store::SqliteStore::read_policy_has(db, key, "doctor-probe")?;
    }
    Ok(schema)
}

/// The place of a key kept in files under `dir` (`KLATCH_KEY_DIR`).
pub(super) fn key_dir_place(dir: &std::ffi::OsStr) -> String {
    format!("key files in {}", shown_path(&PathBuf::from(dir)))
}

/// Where the key lives, as far as the environment and the platform say.
fn key_place(warned: bool) -> String {
    if let Some(dir) = std::env::var_os("KLATCH_KEY_DIR") {
        key_dir_place(&dir)
    } else if std::env::var_os("KLATCH_IDENTITY_FILE").is_some() {
        "this worker's key bundle".to_string()
    } else if cfg!(target_os = "macos") {
        "the macOS Keychain".to_string()
    } else if warned {
        "a key file".to_string()
    } else {
        "the Secret Service".to_string()
    }
}

/// A store that needs no key check: there is none yet, or it is an old plaintext one. `None` when it is encrypted.
pub(super) fn unkeyed_store(db: &Path) -> Option<(Status, String, Option<&'static str>)> {
    if !db.exists() {
        return Some((
            Status::Ok,
            format!(
                "store: no store yet at {}; it is created on first use",
                shown_path(db)
            ),
            None,
        ));
    }
    klatch::store::encrypt::is_plaintext(db).then(|| {
        (
            Status::Warn,
            format!("store: {} is not encrypted (an old prototype store); klatch refuses to use it until you consent to the conversion (#2245), then keeps a backup", shown_path(db)),
            Some("if it is an old store of yours, run one command with KLATCH_MIGRATE_PLAINTEXT=1, for example: KLATCH_MIGRATE_PLAINTEXT=1 klatch who lobby; if you did not put it there, find out who did"),
        )
    })
}

/// The store line when the keystore did not answer in time.
pub(super) fn keystore_stuck_line(db: &Path) -> String {
    format!(
        "store: {} is encrypted, but the keystore did not answer within {} seconds; a dialog asking whether klatch may read the key is probably waiting for you",
        shown_path(db),
        KEYSTORE_PATIENCE.as_secs()
    )
}

/// The archives line when the store key could not be read.
pub(super) fn archives_no_key_line(dir: &Path) -> String {
    format!(
        "archives: {} exists but the store key could not be read, so the files were not checked",
        shown_path(dir)
    )
}

/// The archives line when the directory could not be listed.
pub(super) fn archives_unlistable_line(dir: &Path) -> String {
    format!("archives: {} could not be listed", shown_path(dir))
}

pub(super) fn check_store(r: &mut Report, home: Option<&Path>) {
    let Some(db) = store_path(home) else {
        r.add(
            Status::Fail,
            "store: HOME is not set, so the store cannot be found",
            Some("set HOME or KLATCH_HOME"),
        );
        return;
    };
    if let Some(blocked) = (!db.exists())
        .then(|| klatch::store::modes::blocks_creation(&db))
        .flatten()
    {
        report_blocked(r, &db, &blocked);
        return;
    }
    if let Some((status, line, fix)) = unkeyed_store(&db) {
        r.add(status, line, fix);
        return;
    }
    // asked before the store is opened: closing a descriptor of the file would drop an open connection's locks
    let unwritable = klatch::store::modes::not_writable(&db);
    let Some((warning, found)) = probe_key(&db) else {
        r.add(
            Status::Fail,
            keystore_stuck_line(&db),
            Some("answer the dialog (choose Always Allow), or run any klatch command once from a terminal; see #371 and #372"),
        );
        return;
    };
    if let Some(w) = &warning {
        r.add(Status::Warn, format!("keystore: {w}"), None);
    }
    report_store(r, &db, &key_place(warning.is_some()), found, &unwritable);
}

/// The store line when there is no store and `blocked` keeps one from being made (#2386).
pub(super) fn report_blocked(r: &mut Report, db: &Path, blocked: &Path) {
    r.add(
        Status::Fail,
        format!(
            "store: no store yet at {}, and it cannot be created: {} is not a directory you can write",
            shown_path(db),
            shown_path(blocked)
        ),
        Some("make that directory yours and writable, or set KLATCH_HOME to one that is"),
    );
}

/// The store line for an encrypted store, given what its key does and what of it cannot be written (#2386). A newer
/// schema is said first, since no permission change helps it; a fault of the key is said by `report_key`.
pub(super) fn report_store(
    r: &mut Report,
    db: &Path,
    place: &str,
    found: Result<KeyState, String>,
    unwritable: &[(PathBuf, String)],
) {
    let opening = match &found {
        Ok(KeyState::Opens(schema)) if *schema <= klatch::store::SCHEMA_VERSION => None,
        Ok(KeyState::DoesNotOpen(why)) => Some(why.as_str()),
        _ => return report_key(r, db, place, found),
    };
    if unwritable.is_empty() {
        return report_key(r, db, place, found);
    }
    report_unwritable(r, db, unwritable, opening);
}

fn report_unwritable(
    r: &mut Report,
    db: &Path,
    unwritable: &[(PathBuf, String)],
    opening: Option<&str>,
) {
    let named: Vec<String> = unwritable
        .iter()
        .map(|(p, why)| format!("{} ({why})", shown_path(p)))
        .collect();
    let fix: Vec<String> = unwritable
        .iter()
        .map(|(p, _)| format!("chmod u+w {}", shown_path(p)))
        .collect();
    let opening = opening.map_or(String::new(), |why| format!("; opening it said: {why}"));
    r.add(
        Status::Fail,
        format!(
            "store: the store at {} cannot be written, so commands that write to it fail: {}{opening}",
            shown_path(db),
            named.join(", ")
        ),
        Some(&format!(
            "{}; if that is refused or not enough, check the owner, and for a read-only volume or an immutable flag",
            fix.join("; ")
        )),
    );
}

/// Who can read the store directory and its files (#2148): the store is encrypted, but its sizes and activity times are
/// not, and the key file beside it is private. A warning with the exact commands when group or others have access.
/// Reads metadata only and changes nothing; klatch itself tightens the files it owns the next time it opens the store.
pub(super) fn check_store_modes(r: &mut Report, home: Option<&Path>) {
    if !cfg!(unix) {
        return;
    }
    let Some(db) = store_path(home).filter(|d| d.exists()) else {
        return;
    };
    let open = klatch::store::modes::too_open(&db);
    if open.is_empty() {
        r.add(
            Status::Ok,
            "store permissions: only you can read the store directory and its files",
            None,
        );
        return;
    }
    let dir = db.parent();
    let shown: Vec<String> = open
        .iter()
        .map(|(p, m)| format!("{} ({m:o})", shown_path(p)))
        .collect();
    let fix: Vec<String> = open
        .iter()
        .map(|(p, _)| {
            let m = if Some(p.as_path()) == dir {
                "700"
            } else {
                "600"
            };
            format!("chmod {m} {}", shown_path(p))
        })
        .collect();
    r.add(
        Status::Warn,
        format!(
            "store permissions: other users can read {}; the store is encrypted, but its sizes and activity times are visible",
            shown.join(", ")
        ),
        Some(&fix.join("; ")),
    );
}

/// The store line for an encrypted store: its key is in `place`, is not there, or could not be read.
pub(super) fn report_key(r: &mut Report, db: &Path, place: &str, found: Result<KeyState, String>) {
    match found {
        Ok(KeyState::WrongKey(why)) => r.add(
            Status::Fail,
            format!("store: the key in {place} does not open the store at {}: {why}; growth, proof and passphrase checks were skipped", shown_path(db)),
            Some("this is the wrong key for this store; restore the right key, or klatch admin recover (it asks for the recovery code)"),
        ),
        Ok(KeyState::DoesNotOpen(why)) => r.add(
            Status::Fail,
            format!("store: the store at {} could not be opened (the key in {place} was found): {why}; growth, proof and passphrase checks were skipped", shown_path(db)),
            Some("check the file's permissions and owner, and that no other program holds it open; the key is not known to be at fault"),
        ),
        Ok(KeyState::Opens(schema)) => report_opened(r, db, place, schema),
        Ok(KeyState::Missing) => r.add(
            Status::Fail,
            format!("store: {} is encrypted and its key is not in {place}", shown_path(db)),
            Some("klatch admin recover (it asks for the recovery code); without the key or the code the data cannot be read"),
        ),
        Err(e) => r.add(Status::Fail, format!("store: the key in {place} could not be read: {e}"), Some("check the keystore, or klatch admin recover")),
    }
}

/// The store line for a store the key opens (#2386): a failure when a newer klatch wrote it, because every command of
/// this one refuses it; ok otherwise, saying so when the next command will migrate it.
fn report_opened(r: &mut Report, db: &Path, place: &str, schema: i64) {
    use klatch::store::SCHEMA_VERSION as KNOWN;
    if schema > KNOWN {
        r.add(
            Status::Fail,
            format!("store: {} was written by a newer klatch (schema {schema}, this one knows {KNOWN}); every command of this klatch refuses to open it", shown_path(db)),
            Some("upgrade this klatch (the hooks run the one `klatch init` installed, which may not be the one that migrated the store)"),
        );
        return;
    }
    let pending = if schema < KNOWN {
        format!(
            "; it has schema {schema} and the next command that opens it migrates it to {KNOWN}, after which an older klatch cannot open it"
        )
    } else {
        String::new()
    };
    r.add(
        Status::Ok,
        format!(
            "store: {}, encrypted; the key is in {place}{pending}",
            shown_path(db)
        ),
        None,
    );
}

/// The archive files `klatch admin archive` made (#487): each must open with the store key and pass SQLCipher's page
/// check, because a message moved into one is only a tombstone in the live store. Says nothing when there are none.
pub(super) fn check_archives(r: &mut Report, home: Option<&Path>) {
    let Some(db) = store_path(home) else { return };
    let dir = db.with_file_name("archive");
    if !dir.is_dir() {
        return;
    }
    let Some(key) = key_within_patience(&db) else {
        r.add(
            Status::Warn,
            archives_no_key_line(&dir),
            Some("fix the store line above first; archives open only with the store key"),
        );
        return;
    };
    let Ok(found) = klatch::store::list_archives(&dir, &key) else {
        r.add(Status::Warn, archives_unlistable_line(&dir), None);
        return;
    };
    report_archives(r, &dir, &found);
}

/// One line for each archive file that is not good, then one line counting the good ones.
pub(super) fn report_archives(r: &mut Report, dir: &Path, found: &[klatch::store::ArchiveInfo]) {
    use klatch::store::ArchiveState;
    for a in found {
        report_bad_archive(r, a);
    }
    let good = found.iter().filter_map(|a| match &a.state {
        ArchiveState::Ok { messages, .. } => Some((messages, a.bytes)),
        _ => None,
    });
    let (mut files, mut messages, mut bytes) = (0, 0, 0);
    for (n, size) in good {
        files += 1;
        messages += n;
        bytes += size;
    }
    if files > 0 {
        r.add(
            Status::Ok,
            format!("archives: {files} file{}, {messages} messages, {bytes} bytes in {}; each opens with the store key and passes the page check", if files == 1 { "" } else { "s" }, shown_path(dir)),
            None,
        );
    }
}

/// The line for an archive file that is unusable or was left half made; a good one says nothing here.
fn report_bad_archive(r: &mut Report, a: &klatch::store::ArchiveInfo) {
    use klatch::store::ArchiveState;
    match &a.state {
        ArchiveState::Ok { .. } => {}
        ArchiveState::Unreadable(why) => r.add(
            Status::Fail,
            format!("archives: {} is unusable: {why}", shown_path(&a.path)),
            Some("restore this file from a backup; messages archived into it stay tombstones in the live store until a good copy can be restored, and nothing else is affected"),
        ),
        ArchiveState::Partial => r.add(
            Status::Warn,
            format!("archives: {} was left by an interrupted `klatch admin archive`", shown_path(&a.path)),
            Some("remove it; the live messages were not changed (an archive is put in place before any message becomes a tombstone)"),
        ),
    }
}

/// What a socket nudge does to a member in permission mode `mode` (RESEARCH-NOTES 47.2, #553). A raw socket sender
/// cannot attest a mode, so Claude Code holds its message for a session that bypasses prompts and accepts it for one
/// that prompts. Only modes that were measured are called prompting; anything else is unknown, never fine.
/// How many rows the tables that only grow hold (#487), so a store that is getting large is seen before it is slow.
/// Information only, never a warning: how big is too big, and what to prune, is retention policy (#568, the human's).
/// Read-only, and says nothing when there is no readable store.
pub(super) fn check_growth(r: &mut Report, home: Option<&Path>) {
    let Some(db) = store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let asked = db.clone();
    let counts = within(KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        klatch::store::SqliteStore::read_growth(&asked, &key).ok()
    })
    .flatten();
    let Some(counts) = counts else { return };
    let parts: Vec<String> = counts.iter().map(|(l, n)| format!("{n} {l}")).collect();
    r.add(
        Status::Ok,
        format!(
            "growth: {} (live rows; nothing here is pruned automatically)",
            parts.join(", ")
        ),
        None,
    );
}

/// The failed proofs of the last 24 hours across all terminals (#1310): a warning while there are as many as the
/// alarm level, counts only. The same count the alarm row of the audit is written at; it locks nothing. Says
/// nothing below the level or when there is no readable store.
pub(super) fn check_proof_failures(r: &mut Report, home: Option<&Path>) {
    let Some(db) = store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let now = klatch::member::now();
    let asked = db.clone();
    let census = within(KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        klatch::proof::alarm::read_recent(&asked, &key, now).ok()
    })
    .flatten();
    report_proof_failures(r, census);
}

/// The warning for `census` (failures, distinct terminals): nothing when the store could not be read, or below the level.
pub(super) fn report_proof_failures(r: &mut Report, census: Option<(u64, u64)>) {
    let Some((failures, terminals)) = census else {
        return;
    };
    if failures >= klatch::proof::alarm::CEILING {
        r.add(
            Status::Warn,
            format!("proof failures: {failures} wrong admin passphrases or recovery codes in the last 24 hours, from {terminals} terminals (the alarm level is {}); nothing is locked by this, the wait of each terminal is unchanged", klatch::proof::alarm::CEILING),
            Some("if these were not you, someone is guessing: see the failed proofs in `klatch admin audit`, find what is opening terminals, and consider a longer passphrase (`klatch admin init-passphrase`)"),
        );
    }
}

/// A credential with under a day of hard life left (#2864): the doctor warns before it ends, because a service whose
/// credential has ended fails every call and nothing else says so. Reads the credentials read-only with the key the
/// other checks use; names members and times, never a token or its hash. Says nothing when there is no readable store
/// or no credential that has not ended.
pub(super) fn check_credential_expiry(r: &mut Report, home: Option<&Path>) {
    let Some(db) = store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let asked = db.clone();
    let ends = within(KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        klatch::store::SqliteStore::read_credential_ends(&asked, &key).ok()
    })
    .flatten();
    report_credential_expiry(r, ends.unwrap_or_default(), klatch::member::now());
}

/// The lines for the (member, expiry, cap) of credentials not revoked, at `now`: one warning naming each that ends
/// within 24 hours, else one ok line while any still stands; nothing when all have ended.
pub(super) fn report_credential_expiry(r: &mut Report, ends: Vec<(String, i64, i64)>, now: i64) {
    use klatch::domain::time_left::{WARN_BELOW_SECS, hard_end, time_left};
    let live: Vec<(String, i64)> = ends
        .into_iter()
        .map(|(m, expires, cap)| (m, hard_end(expires, cap) - now))
        .filter(|(_, left)| *left > 0)
        .collect();
    if live.is_empty() {
        return;
    }
    let near: Vec<String> = live
        .iter()
        .filter(|(_, left)| *left < WARN_BELOW_SECS)
        .map(|(m, left)| format!("{} ends in {}", klatch::domain::shown(m), time_left(*left)))
        .collect();
    if near.is_empty() {
        r.add(
            Status::Ok,
            format!(
                "credentials: {} live, none ends within 24 hours",
                live.len()
            ),
            None,
        );
    } else {
        r.add(
            Status::Warn,
            format!("credentials ending within 24 hours: {}", near.join("; ")),
            Some("a member whose credential ends fails every call without a word; see `klatch worker list`, then issue a new bundle before it ends (`klatch worker issue`, DOGFOOD.md section 10.5 for the status room)"),
        );
    }
}

/// Whether the admin passphrase is set (#1262): a warning while it is not, because until then the first
/// `klatch admin init-passphrase` proves nothing and a program with a terminal could run it before the human. Reads
/// the store read-only; sets, issues and asks for nothing. Says nothing when there is no readable store.
pub(super) fn check_passphrase(r: &mut Report, home: Option<&Path>) {
    let Some(db) = store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let asked = db.clone();
    let set = within(KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        klatch::store::SqliteStore::read_policy_has(&asked, &key, klatch::proof::VERIFIER_KEY).ok()
    })
    .flatten();
    report_passphrase(r, set);
}

/// The warning for `set` (`None` when it could not be read): only an unset passphrase is reported.
pub(super) fn report_passphrase(r: &mut Report, set: Option<bool>) {
    if set == Some(false) {
        r.add(
            Status::Warn,
            "admin passphrase: no admin passphrase is set; until you set one, any program that can open a terminal as your user could set it first",
            Some("run `klatch admin init-passphrase` yourself, in a terminal; doctor and init never set it"),
        );
    }
}

/// The permission modes the hooks recorded: member, mode, and when. `None` when the store or its key cannot be read,
/// which the store line already reports.
fn recorded_modes(db: &Path) -> Option<Vec<(String, String, i64)>> {
    let asked = db.to_path_buf();
    within(KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        klatch::store::SqliteStore::read_member_modes(&asked, &key).ok()
    })
    .flatten()
}

/// Members whose last hook input said they bypass permission prompts: a socket nudge to them is held (#553). Reads
/// the modes the hooks recorded, read-only, and writes nothing, settings included (the choice is #552, the human's).
pub(super) fn check_modes(r: &mut Report, home: Option<&Path>) {
    let Some(db) = store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let Some(modes) = recorded_modes(&db) else {
        return;
    };
    super::modes::report_modes(r, &modes, super::modes::now_secs());
}

/// Recovery attempts recorded beside the store and not settled (#1636): failed guesses at the recovery code, which
/// are audited only when a recovery later succeeds and the store opens, are otherwise visible only in that file.
/// A warning while there is any, with the count. Reads the file only (no store, no key), so it also works when the
/// store cannot be read, which is when the file is written.
pub(super) fn check_recovery_attempts(r: &mut Report, home: Option<&Path>) {
    if let Some(db) = store_path(home) {
        check_attempts_file(r, &db);
    }
}

pub(super) fn check_attempts_file(r: &mut Report, db: &Path) {
    let n = klatch::proof::recovery_attempts_recorded(db);
    report_recovery_attempts(r, n, &klatch::proof::recovery_attempts_file(db));
}

pub(super) fn report_recovery_attempts(r: &mut Report, n: u32, file: &Path) {
    if n == 0 {
        return;
    }
    r.add(
        Status::Warn,
        format!(
            "{} recorded in {} and no recovery has settled any yet (a count of {} means the file could not be read safely: a link, a pipe or one over the size cap)",
            klatch::proof::attempts_phrase(n),
            shown_path(file),
            u32::MAX
        ),
        Some("if these were not you, someone is guessing the recovery code (it carries 256 bits, so this is detection, not a risk of success); the file is audited and removed the next time a recovery succeeds and the store opens"),
    );
}

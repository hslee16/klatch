//! Moving a plaintext database to the encrypted format, in place (#164, R39).
//!
//! The copy is made beside the original and checked (every table's row count, the schema version and SQLCipher's
//! page check) before anything is replaced. The swap keeps the plaintext reachable under a second name until the
//! encrypted file is in place, then overwrites it with zeros and removes it, so a crash at any step loses nothing and
//! the next run finishes the job: a second name that still is the database is only taken away, never overwritten, and
//! any other file found under that name stops the conversion untouched (#2363). The database file itself is the lock (`flock`), so no lock file is left behind and
//! several processes converting at once convert once.
//!
//! Beside an encrypted database, a file under the second name is destroyed only when it can be that plaintext (#2364):
//! anything else, and anything under the copy's name, belongs to whoever put it there.

use crate::domain::{Error, Result};
use crate::keys::Key;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags, params};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What `ensure_encrypted` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There was nothing to do: no file, or it is already encrypted.
    Nothing,
    /// A plaintext copy left by an interrupted run was overwritten and removed.
    Scrubbed,
    /// A plaintext database was converted.
    Encrypted { tables: usize, rows: u64 },
}

const PLAIN_HEADER: &[u8; 16] = b"SQLite format 3\0";

fn io(what: &str, e: impl std::fmt::Display) -> Error {
    // the text of an open failure carries the file path (#1811)
    Error::Backend(format!(
        "encrypting the store: {what}: {}",
        crate::domain::shown(e.to_string())
    ))
}

/// SQLite's failure in the step `what`: a lock that outlasted the wait is `Busy`, as for any store call (#2972).
fn sql_error(what: &str, e: &rusqlite::Error) -> Error {
    match (is_busy(e), io(what, e)) {
        (true, Error::Backend(text)) => Error::Busy(text),
        (_, other) => other,
    }
}

/// Another process still has the plaintext open after `BUSY_WAIT`, or keeps writing to it: worth trying again.
fn still_in_use(why: &str) -> Error {
    Error::Busy(format!("encrypting the store: copying: {why}"))
}

fn sidecar(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// Whether the file starts with the plain SQLite header: an encrypted file never does.
pub fn is_plaintext(path: &Path) -> bool {
    let mut head = [0u8; 16];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == PLAIN_HEADER
}

/// Overwrite every byte of the file with zeros, flush it to disk, then remove it. Best effort on media that move
/// data around (flash, copy-on-write file systems): it removes the easy copy, not forensic ones.
pub fn scrub_and_remove(path: &Path) -> Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| io("opening the old copy", e))?;
    let len = f
        .metadata()
        .map_err(|e| io("sizing the old copy", e))?
        .len();
    f.seek(SeekFrom::Start(0)).map_err(|e| io("seeking", e))?;
    let zeros = [0u8; 8192];
    let mut left = len;
    while left > 0 {
        let n = left.min(zeros.len() as u64) as usize;
        f.write_all(&zeros[..n]).map_err(|e| io("overwriting", e))?;
        left -= n as u64;
    }
    f.sync_all().map_err(|e| io("flushing", e))?;
    drop(f);
    std::fs::remove_file(path).map_err(|e| io("removing the old copy", e))
}

/// Take the exclusive lock on the directory that holds the database. The database file itself cannot carry it: on some
/// systems `flock` and the locks SQLite takes on the file conflict. The directory is not replaced by the swap, so one
/// lock covers the whole conversion, and nothing is left behind.
pub fn lock_dir(path: &Path) -> Result<File> {
    let f = open_dir(path)?;
    f.lock().map_err(|e| io("locking the store directory", e))?;
    Ok(f)
}

/// The shared lock on the same directory: many openers hold it together, and only a conversion or key rotation (the
/// exclusive lock) is kept apart from them.
pub fn lock_dir_shared(path: &Path) -> Result<File> {
    let f = open_dir(path)?;
    f.lock_shared()
        .map_err(|e| io("locking the store directory", e))?;
    Ok(f)
}

fn open_dir(path: &Path) -> Result<File> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    File::open(dir).map_err(|e| io("opening the store directory", e))
}

/// Whether the two paths are names of one file. A symbolic link is compared as itself, not as what it points to.
fn same_file(a: &Path, b: &Path) -> bool {
    let id = |p: &Path| std::fs::symlink_metadata(p).map(|m| (m.dev(), m.ino()));
    matches!((id(a), id(b)), (Ok(a), Ok(b)) if a == b)
}

/// Take away `old` when it is a second name of the database, left by a swap that did not finish. It holds nothing the
/// database does not, and overwriting it would overwrite the database, so it is only unlinked.
fn drop_second_name(path: &Path, old: &Path) -> Result<()> {
    if !same_file(path, old) {
        return Ok(());
    }
    std::fs::remove_file(old).map_err(|e| io("removing the second name of the store", e))
}

const RECORD_TAG: &str = "klatch conversion record 1";

/// What a conversion writes, durably, before the swap (#2561): the identity of the plaintext file it is about to keep
/// under the second name (device, inode and length; a scrub keeps the length). Only a file this names is destroyed
/// later, so a plaintext database a person put at that name is never taken for a leftover. A leftover of a build that
/// wrote no record is not named by anything and stays where it is.
fn record_body(file: &Path) -> Result<String> {
    let m = std::fs::symlink_metadata(file).map_err(|e| io("reading the plaintext store", e))?;
    Ok(format!(
        "{RECORD_TAG}\n{} {} {}\n",
        m.dev(),
        m.ino(),
        m.len()
    ))
}

/// Write the record naming the plaintext database at `file` and put it on disk, with the directory entry, before the
/// caller does anything that keeps that file under the second name.
fn write_record(rec: &Path, file: &Path, dir: &File) -> Result<()> {
    let body = record_body(file)?;
    let mut f = File::create(rec).map_err(|e| io("writing the conversion record", e))?;
    f.write_all(body.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|e| io("writing the conversion record", e))?;
    dir.sync_all()
        .map_err(|e| io("flushing the conversion record", e))
}

/// Whether the record at `rec` names the regular file at `old`. A missing, unreadable or foreign record names nothing.
fn record_names(rec: &Path, old: &Path) -> bool {
    // asked first: opening a pipe would wait for its writer
    if !std::fs::symlink_metadata(old).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let Ok(body) = std::fs::read_to_string(rec) else {
        return false;
    };
    record_body(old).is_ok_and(|now| now == body)
}

/// Remove the record once what it names is gone, or when it names nothing.
fn drop_record(rec: &Path) {
    let _ = std::fs::remove_file(rec);
}

/// The copy is encrypted from its first page, so a plain database under its name is not a copy klatch was writing, and
/// the conversion that needs the name stops. Anything else there cannot be told from a copy that was cut short.
fn refuse_plaintext_copy_name(enc: &Path) -> Result<()> {
    if !std::fs::metadata(enc).is_ok_and(|m| m.is_file()) || !is_plaintext(enc) {
        return Ok(());
    }
    Err(io(
        "making the encrypted copy",
        "a plaintext database has the store's name with `.encrypting` added; klatch did not touch it: move it somewhere else and run the command again",
    ))
}

/// A conversion needs the `.old` name. Whatever holds it and is not the database cannot be shown to be a copy of
/// anything, so it is neither removed nor overwritten.
fn refuse_taken_name(old: &Path) -> Result<()> {
    if std::fs::symlink_metadata(old).is_err() {
        return Ok(());
    }
    Err(io(
        "keeping the old copy",
        "another file already has the store's name with `.old` added; klatch did not touch it: move it somewhere else and run the command again",
    ))
}

/// Whether a conversion of the plaintext database at `path` can use the two names it needs, asked before anything
/// is written for it. Under the directory lock, so a conversion running now is not mistaken for a leftover.
pub fn check_old_name(path: &Path) -> Result<()> {
    let _lock = lock_dir(path)?;
    let old = sidecar(path, ".old");
    if is_plaintext(path) {
        if !same_file(path, &old) {
            refuse_taken_name(&old)?;
        }
        refuse_plaintext_copy_name(&sidecar(path, ".encrypting"))?;
    }
    Ok(())
}

/// Bring the store at `path` to the encrypted format if it is not there yet, and remove any plaintext a previous run
/// left, saying so on stderr. Cheap when there is nothing to do (file header reads and `stat`s), so it runs before
/// every open; a file under the second name that no conversion left does not make openers take the lock.
pub fn ensure_encrypted(path: &Path, key: &Key) -> Result<Outcome> {
    ensure_encrypted_consenting(path, key, Some(&|| Ok(())))
}

/// `ensure_encrypted` with the consent to adopt a plaintext database passed in and judged under the directory lock
/// (#2856): `None` refuses to convert a plaintext file found there, whatever was checked before the lock was taken,
/// and `Some(before)` runs `before` under the lock once the file is seen to be plaintext and before it is read (the
/// caller's backup), so a file swapped in after the caller's own check is never adopted unseen.
pub fn ensure_encrypted_consenting(
    path: &Path,
    key: &Key,
    consent: Option<&dyn Fn() -> Result<()>>,
) -> Result<Outcome> {
    let old = sidecar(path, ".old");
    let rec = sidecar(path, ".converting");
    if nothing_to_convert(path, &old, &rec) {
        return Ok(Outcome::Nothing);
    }
    let lock = lock_dir(path)?;
    if !path.exists() {
        return Ok(Outcome::Nothing);
    }
    drop_second_name(path, &old)?;
    if is_plaintext(path) {
        let Some(before) = consent else {
            return Err(io(
                "converting the store",
                "a plaintext database needs KLATCH_MIGRATE_PLAINTEXT=1 to be adopted; left as it is",
            ));
        };
        return adopt_plaintext(path, key, &lock, before);
    }
    if record_names(&rec, &old) {
        flush_names(&lock);
        scrub_and_remove(&old)?;
        drop_record(&rec);
        // written even with no terminal: a file was destroyed
        eprintln!(
            "klatch: overwrote and removed {}, the plaintext a conversion that did not finish left beside the encrypted store",
            crate::domain::shown_path(&old)
        );
        return Ok(Outcome::Scrubbed);
    }
    // the record names nothing now: what it named is gone, or never reached the second name
    drop_record(&rec);
    Ok(Outcome::Nothing)
}

/// No plaintext at `path` and no conversion that left something beside it: decided before the directory is locked.
fn nothing_to_convert(path: &Path, old: &Path, rec: &Path) -> bool {
    !is_plaintext(path)
        && !same_file(path, old)
        && !record_names(rec, old)
        && std::fs::symlink_metadata(rec).is_err()
}

/// Convert the plaintext database at `path`, under the directory lock `lock`, after `before` (the caller's backup).
fn adopt_plaintext(
    path: &Path,
    key: &Key,
    lock: &File,
    before: &dyn Fn() -> Result<()>,
) -> Result<Outcome> {
    let (enc, old) = (sidecar(path, ".encrypting"), sidecar(path, ".old"));
    let rec = sidecar(path, ".converting");
    refuse_taken_name(&old)?;
    refuse_plaintext_copy_name(&enc)?;
    before()?;
    // under the lock nobody else is writing the copy: a leftover one is from a run that died
    let _ = std::fs::remove_file(&enc);
    drop_record(&rec);
    // the plaintext stays locked against every other process until the swap and the scrub are done (#373)
    let (tables, rows, held) = convert(path, &enc, key)?;
    write_record(&rec, path, lock)?;
    swap(path, &enc, &old)?;
    flush_names(lock);
    scrub_and_remove(&old)?;
    drop_record(&rec);
    drop(held);
    Ok(Outcome::Encrypted { tables, rows })
}

/// Ask for the directory's names to reach the disk, so that the zeros written over the plaintext cannot outlast the
/// rename that put the encrypted file in its place. Best effort: a file system that cannot flush a directory must not
/// stop the store from opening.
fn flush_names(dir: &File) {
    #[cfg(test)]
    synced::note_dir();
    let _ = dir.sync_all();
}

/// Put the contents of the file at `path` on disk, so a rename of it cannot reach the disk before them (#2568).
fn flush_file(path: &Path) -> Result<()> {
    #[cfg(test)]
    synced::note_file(path);
    File::open(path)
        .and_then(|f| f.sync_all())
        .map_err(|e| io("flushing the copy of the backup", e))
}

/// A test seam: what was flushed, in this thread.
#[cfg(test)]
pub(crate) mod synced {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    thread_local! {
        static LOG: RefCell<(Vec<PathBuf>, usize)> = const { RefCell::new((Vec::new(), 0)) };
    }

    pub(super) fn note_file(p: &Path) {
        LOG.with(|l| l.borrow_mut().0.push(p.to_path_buf()));
    }
    pub(super) fn note_dir() {
        LOG.with(|l| l.borrow_mut().1 += 1);
    }
    pub(crate) fn clear() {
        LOG.with(|l| *l.borrow_mut() = (Vec::new(), 0));
    }
    pub(crate) fn files() -> Vec<PathBuf> {
        LOG.with(|l| l.borrow().0.clone())
    }
    pub(crate) fn dirs() -> usize {
        LOG.with(|l| l.borrow().1)
    }
}

/// How many times a copy is made again because another process wrote to the plaintext between the copy and the lock
/// that holds it still.
const COPY_ATTEMPTS: usize = 5;

/// Copy the plaintext database into a new encrypted file and check the copy. Returns the table and row counts and
/// the connection that still holds the plaintext locked: an old klatch (plaintext, no directory lock) that writes
/// between the copy and the swap would lose that write, and one that is still writing after the swap would
/// write beside the new file, so nothing may write until the caller has swapped and dropped the guard (#373).
fn convert(path: &Path, enc: &Path, key: &Key) -> Result<(usize, u64, Connection)> {
    for _ in 0..COPY_ATTEMPTS {
        if let Some(done) = copy_once(path, enc, key)? {
            return Ok(done);
        }
        // someone wrote in the gap: the copy is stale, make it again
        let _ = std::fs::remove_file(enc);
    }
    Err(still_in_use(
        "the store kept being written to by another klatch; stop it and run this again",
    ))
}

/// How long the plaintext may stay busy (another klatch has it open) before the conversion gives up.
#[cfg(not(test))]
const BUSY_WAIT: Duration = Duration::from_secs(5);
#[cfg(test)]
const BUSY_WAIT: Duration = Duration::from_millis(300);

/// A test seam: code to run in the instant between the copy being committed and the plaintext being locked again,
/// which is where an old klatch's write would otherwise be lost (#373).
#[cfg(test)]
pub(crate) mod between_copy_and_lock {
    use std::cell::RefCell;

    type Hook = Box<dyn FnMut()>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    pub(crate) fn set(f: impl FnMut() + 'static) {
        HOOK.with(|h| *h.borrow_mut() = Some(Box::new(f)));
    }

    pub(super) fn run() {
        HOOK.with(|h| {
            if let Some(f) = h.borrow_mut().as_mut() {
                f();
            }
        });
    }
}

/// Switch the plaintext database to rollback-journal mode. SQLite refuses while any other connection is open and
/// does not always wait for it, so this asks again every 20 ms for `BUSY_WAIT`: an old klatch that opens and closes
/// the store for each command leaves gaps, one that keeps it open (a long-lived process) does not, and then the
/// caller (the conversion, a restore) stops with a message instead of going on under it. `Err(None)` says it is still
/// open elsewhere after the wait; `Err(Some(_))` is any other failure.
fn leave_write_ahead_mode(conn: &Connection) -> std::result::Result<(), Option<rusqlite::Error>> {
    let started = std::time::Instant::now();
    loop {
        let said = conn.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get::<_, String>(0));
        match mode_switch(said) {
            Switch::Done => return Ok(()),
            Switch::Failed(e) => return Err(Some(e)),
            Switch::Wait => {}
        }
        if started.elapsed() >= BUSY_WAIT {
            return Err(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What SQLite's answer to the journal mode change means.
#[derive(Debug)]
enum Switch {
    /// The database is in rollback-journal mode now.
    Done,
    /// Another connection is in the way: SQLite said busy or locked, or kept the old mode (which it does, without
    /// an error, when it cannot change it). Ask again.
    Wait,
    /// Anything else is not going to get better by waiting.
    Failed(rusqlite::Error),
}

fn mode_switch(said: rusqlite::Result<String>) -> Switch {
    match said {
        Ok(mode) if mode.eq_ignore_ascii_case("delete") => Switch::Done,
        Ok(_) => Switch::Wait,
        Err(e) if is_busy(&e) => Switch::Wait,
        Err(e) => Switch::Failed(e),
    }
}

/// Whether SQLite said the database is busy or locked by another connection.
fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(f, _)
            if matches!(
                f.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

/// One copy. `None` when the plaintext changed between the end of the copy and the lock taken again.
fn copy_once(path: &Path, enc: &Path, key: &Key) -> Result<Option<(usize, u64, Connection)>> {
    let sql = |e: rusqlite::Error| sql_error("copying", &e);
    super::sqlcipher_ready();
    let conn = Connection::open(path).map_err(sql)?;
    conn.busy_timeout(Duration::from_secs(5)).map_err(sql)?;
    // Rollback-journal mode: a lock then keeps every other process out, readers too, and closing the connection
    // touches no file by name. Leaving write-ahead mode needs every other connection closed: a store another
    // klatch still holds open is refused (after the wait) instead of being converted under it.
    leave_write_ahead_mode(&conn).map_err(|e| match e {
        Some(e) => sql(e),
        None => still_in_use("another klatch has the store open; stop it and run this again"),
    })?;
    conn.execute_batch("BEGIN EXCLUSIVE").map_err(sql)?;
    let before: i64 = conn
        .query_row("PRAGMA data_version", [], |r| r.get(0))
        .map_err(sql)?;
    let pragma = key.sqlcipher_pragma();
    crate::store::sqlite::backup::create_private_file(enc).map_err(|e| io("copying", e))?;
    conn.execute(
        "ATTACH DATABASE ?1 AS enc KEY ?2",
        params![enc.to_string_lossy(), pragma.as_str()],
    )
    .map_err(sql)?;
    conn.query_row("SELECT sqlcipher_export('enc')", [], |_| Ok(()))
        .map_err(sql)?;
    let version: i64 = conn
        .query_row("PRAGMA main.user_version", [], |r| r.get(0))
        .map_err(sql)?;
    conn.execute_batch(&format!("PRAGMA enc.user_version = {version}"))
        .map_err(sql)?;
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM main.sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
        )
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(sql)?;
    let mut rows = 0u64;
    for t in &tables {
        let q = |db: &str| -> rusqlite::Result<i64> {
            conn.query_row(&format!("SELECT count(*) FROM {db}.\"{t}\""), [], |r| {
                r.get(0)
            })
        };
        let (a, b) = (q("main").map_err(sql)?, q("enc").map_err(sql)?);
        if a != b {
            return Err(io(
                "verifying",
                format!("table {t} has {a} rows and its copy {b}"),
            ));
        }
        rows += a as u64;
    }
    conn.execute_batch("COMMIT").map_err(sql)?;
    // (detached, so the exclusive lock below covers the plaintext only and the copy can be opened to verify it)
    conn.execute_batch("DETACH DATABASE enc").map_err(sql)?;
    #[cfg(test)]
    between_copy_and_lock::run();
    // the copy is on disk and the plaintext lock was let go for an instant: take it again and see whether anyone
    // wrote in between; if so the copy is stale
    conn.execute_batch("BEGIN EXCLUSIVE").map_err(sql)?;
    let after: i64 = conn
        .query_row("PRAGMA data_version", [], |r| r.get(0))
        .map_err(sql)?;
    if after != before {
        let _ = conn.execute_batch("ROLLBACK");
        return Ok(None);
    }
    verify_copy(enc, key, version, tables.len())?;
    Ok(Some((tables.len(), rows, conn)))
}

/// Open the finished copy as a stranger would and check it: the key opens it, the version matches, SQLCipher's page
/// check finds nothing wrong.
fn verify_copy(enc: &Path, key: &Key, version: i64, tables: usize) -> Result<()> {
    let sql = |e: rusqlite::Error| sql_error("verifying the copy", &e);
    super::sqlcipher_ready();
    let c = Connection::open(enc).map_err(sql)?;
    c.pragma_update(None, "key", key.sqlcipher_pragma().as_str())
        .map_err(sql)?;
    let n: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )
        .map_err(sql)?;
    let v: i64 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(sql)?;
    let problems: Vec<String> = c
        .prepare("PRAGMA cipher_integrity_check")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(sql)?;
    let same_shape = n as usize == tables && v == version;
    if !same_shape || !problems.is_empty() {
        return Err(io(
            "verifying the copy",
            format!(
                "{n} tables of {tables}, version {v} of {version}, {} page problems",
                problems.len()
            ),
        ));
    }
    Ok(())
}

/// Scrub and remove `side` if it is there. An old klatch closing the database removes its own log files, so a file
/// that vanishes while this works on it is what was wanted, not a failure.
fn scrub_if_present(side: &Path) -> Result<()> {
    if !side.exists() {
        return Ok(());
    }
    match scrub_and_remove(side) {
        Err(_) if !side.exists() => Ok(()),
        done => done,
    }
}

/// Put the encrypted copy in place. The plaintext stays reachable as `old` until the new file is the database, so a
/// crash here loses nothing; its write-ahead log and shared memory file go first, because a stale log beside the new
/// file would be applied to it.
fn swap(path: &Path, enc: &Path, old: &Path) -> Result<()> {
    for ext in ["-wal", "-shm"] {
        let side = sidecar(path, ext);
        scrub_if_present(&side)?;
    }
    std::fs::hard_link(path, old).map_err(|e| io("keeping the old copy", e))?;
    std::fs::rename(enc, path).map_err(|e| {
        // best effort: the next run takes the name away if this cannot
        let _ = drop_second_name(path, old);
        io("putting the copy in place", e)
    })
}

/// Whether the encrypted file at `path` opens with `key` and passes SQLCipher's page check. Changes nothing.
pub(crate) fn check_opens(path: &Path, key: &Key) -> Result<()> {
    match open_check(path, key)? {
        OpenCheck::Whole => Ok(()),
        OpenCheck::WrongKey => Err(io("checking the copy", "it does not open with this key")),
        OpenCheck::Damaged(n) => Err(io("checking the copy", format!("{n} damaged pages"))),
    }
}

/// What `open_check` found.
#[derive(Debug, PartialEq, Eq)]
pub enum OpenCheck {
    /// It opens and every page passes.
    Whole,
    /// It does not open with the key: not a store, or under another key.
    WrongKey,
    /// It opens, and this many pages fail the check.
    Damaged(usize),
}

fn open_check(path: &Path, key: &Key) -> Result<OpenCheck> {
    let sql = |e: rusqlite::Error| sql_error("checking the copy", &e);
    super::sqlcipher_ready();
    let c = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(sql)?;
    c.pragma_update(None, "key", key.sqlcipher_pragma().as_str())
        .map_err(|e| io("checking the copy", e))?;
    if c.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .is_err()
    {
        return Ok(OpenCheck::WrongKey);
    }
    let problems: Vec<String> = c
        .prepare("PRAGMA cipher_integrity_check")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(sql)?;
    Ok(match problems.len() {
        0 => OpenCheck::Whole,
        n => OpenCheck::Damaged(n),
    })
}

/// Whether the backup at `backup` opens with `key` and passes the page check that a restore runs on it: the proof
/// that a recovery code is the backup's (#2367). The backup is looked at as a private copy beside `db`, which is
/// removed again, so the file named is never opened by SQLite itself (it could create a log beside it). Changes
/// nothing else.
pub fn check_backup(db: &Path, backup: &Path, key: &Key) -> Result<OpenCheck> {
    let _lock = lock_dir(db)?;
    let copy = sidecar(db, ".proving");
    let _ = std::fs::remove_file(&copy);
    let seen = std::fs::copy(backup, &copy)
        .map_err(|e| io("reading the backup", e))
        .and_then(|_| open_check(&copy, key));
    let _ = std::fs::remove_file(&copy);
    seen
}

const IN_USE: &str = "restoring the store: nothing was restored: another klatch has the store open; stop it (a server, an MCP server, a `klatch wait`, a worker) and run this again";

const ORPHAN_LOG: &str = "restoring the store: nothing was restored: there is no store but a log of one (its name ends in -wal or -journal) is left where it was; stop every klatch, move that file away and run this again";

fn not_restored(why: &'static str) -> Error {
    Error::Backend(why.into())
}

/// A restore that waited for another process's lock and gave up: `Busy`, so it exits as a lock timeout (#2972).
fn held_elsewhere() -> Error {
    Error::Busy(IN_USE.into())
}

/// Why `hold_alone` did not get the store.
enum NotHeld {
    /// SQLite says the file is not a database or is malformed: damaged, or under another key.
    Unreadable(Error),
    /// Anything else, another connection among them: the restore stops.
    Refused(Error),
}

/// Whether SQLite said the file cannot be read as a database. Not busy, not permission, not a disk failure: only
/// these two let a restore treat the current store as damaged.
fn says_damaged(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(f, _)
            if matches!(
                f.code,
                rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
            )
    )
}

/// A keyed connection that leaves the log alone when it closes: closing the last connection otherwise folds the log
/// into the file and removes it, which would change a damaged store before it is kept (#2365).
fn keyed_keeping_the_log(db: &Path, key: &Key) -> rusqlite::Result<Connection> {
    super::sqlcipher_ready();
    let c = Connection::open(db)?;
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    c.busy_timeout(BUSY_WAIT)?;
    c.pragma_update(None, "key", key.sqlcipher_pragma().as_str())?;
    Ok(c)
}

fn is_empty_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() == 0)
}

/// Whether the store file at `db` is one a restore treats as damaged: empty, or SQLite cannot read its schema with
/// `key`. Reads only, and keeps the log where it is. A plaintext database is not damaged: it has its own rules.
pub fn is_damaged(db: &Path, key: &Key) -> bool {
    // an empty file is not given to SQLite, which removes the log beside one
    is_empty_file(db)
        || !is_plaintext(db)
            && keyed_keeping_the_log(db, key)
                .and_then(|c| c.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())))
                .is_err_and(|e| says_damaged(&e))
}

/// Prove that no other connection has the store at `db` open, and keep it that way: the returned connection holds the
/// store alone until it is dropped (#2362). The directory lock cannot do this, because openers let go of it once the
/// store is open. Leaving write-ahead mode needs every other connection closed, idle ones too, and folds the whole log
/// into the file, so the file is complete on its own. In rollback-journal mode the exclusive transaction then keeps
/// everyone out, and closing the connection touches no file by name, so the file may be renamed under it.
fn hold_alone(db: &Path, key: &Key) -> std::result::Result<Connection, NotHeld> {
    let opening = |e: rusqlite::Error| {
        let damaged = says_damaged(&e);
        let why = match is_busy(&e) {
            true => held_elsewhere(),
            false => io("opening the current store (is the key right?)", e),
        };
        match damaged {
            true => NotHeld::Unreadable(why),
            false => NotHeld::Refused(why),
        }
    };
    let in_use = || NotHeld::Refused(held_elsewhere());
    let c = keyed_keeping_the_log(db, key).map_err(opening)?;
    c.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(opening)?;
    leave_write_ahead_mode(&c).map_err(|e| match e {
        Some(e) => opening(e),
        None => in_use(),
    })?;
    c.execute_batch("BEGIN EXCLUSIVE").map_err(opening)?;
    // someone who opens without the directory lock may have put write-ahead mode back before the lock was taken,
    // and in that mode an exclusive transaction does not keep readers out
    let mode: String = c
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .map_err(opening)?;
    if !mode.eq_ignore_ascii_case("delete") {
        return Err(in_use());
    }
    Ok(c)
}

/// `hold_alone` for a store SQLite cannot read. SQLite's own `unix-excl` file layer makes the first lock on a file an
/// exclusive one against other processes and keeps it while the connection is open, so asking for the schema locks the
/// file before its first page is read, whatever the read then says. A connection in write-ahead mode holds the shared
/// lock for as long as it is open, so this is refused while one is. `locking_mode=EXCLUSIVE` makes SQLite ask for the
/// exclusive level when it opens a log, which also finds a connection of this process (one with a log that is not
/// empty). The lock lasts until the returned connection is dropped.
fn hold_damaged_alone(db: &Path) -> Result<Connection> {
    let locking = |e: rusqlite::Error| match is_busy(&e) {
        true => held_elsewhere(),
        false => io("locking the damaged store, nothing was restored", e),
    };
    super::sqlcipher_ready();
    let c = Connection::open_with_flags_and_vfs(db, OpenFlags::SQLITE_OPEN_READ_WRITE, "unix-excl")
        .map_err(locking)?;
    // a file that may not be written is opened for reading only, and then no exclusive lock is taken
    if c.is_readonly("main").map_err(locking)? {
        return Err(io(
            "locking the damaged store, nothing was restored",
            "it may not be written",
        ));
    }
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .map_err(locking)?;
    c.busy_timeout(BUSY_WAIT).map_err(locking)?;
    c.query_row("PRAGMA locking_mode=EXCLUSIVE", [], |_| Ok(()))
        .map_err(locking)?;
    match c.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())) {
        Err(e) if !says_damaged(&e) => Err(locking(e)),
        _ => Ok(c),
    }
}

/// How many replaced stores of one kind may be kept beside one store before a restore asks for room.
const KEPT_COPIES: u32 = 100;

/// The names under which replaced stores of one kind (`suffix`) are kept: `<db><suffix>`, then `-2`, `-3` and so on.
fn kept_names<'a>(db: &'a Path, suffix: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
    (1..=KEPT_COPIES).map(move |n| match n {
        1 => sidecar(db, suffix),
        n => sidecar(db, &format!("{suffix}-{n}")),
    })
}

/// Whether nothing has the name, nor the name of a log or shared memory file that SQLite would take for its own.
fn is_free_name(name: &Path) -> bool {
    ["", "-wal", "-shm", "-journal"]
        .iter()
        .all(|ext| std::fs::symlink_metadata(sidecar(name, ext)).is_err())
}

/// Give the damaged store and its logs a second name each (hard links, so nothing is moved or copied yet), under a
/// name that no restore ever removes or overwrites.
fn keep_damaged(db: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let aside = kept_names(db, ".damaged")
        .find(|a| is_free_name(a))
        .ok_or_else(|| {
            io(
                "keeping the damaged store",
                "nothing was restored: too many damaged copies are kept beside it; move some away",
            )
        })?;
    let mut made = Vec::new();
    for ext in ["", "-wal", "-journal"] {
        let (from, to) = (sidecar(db, ext), sidecar(&aside, ext));
        if !ext.is_empty() && std::fs::symlink_metadata(&from).is_err() {
            continue;
        }
        if let Err(e) = std::fs::hard_link(&from, &to) {
            unlink(&made);
            return Err(io("keeping the damaged store", e));
        }
        made.push(to);
    }
    Ok((aside, made))
}

/// Give the store a second name to be kept under when the backup takes its first one. Nothing is moved, so the store's
/// name never stands empty, where the next open would make a new store (#2366). A name that already is this store was
/// left by a restore that died before the swap, and is used again; a name that holds anything else is never taken.
/// Returns the name, and the link if this call made it.
fn keep_before_restore(db: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    let names = || kept_names(db, ".before-restore");
    if let Some(left) = names().find(|a| same_file(db, a)) {
        return Ok((left, None));
    }
    let aside = names().find(|a| is_free_name(a)).ok_or_else(|| {
        io(
            "keeping the current store",
            "nothing was restored: too many copies from before earlier restores are kept beside it; move some away",
        )
    })?;
    std::fs::hard_link(db, &aside).map_err(|e| io("keeping the current store", e))?;
    Ok((aside.clone(), Some(aside)))
}

/// Take back the second names of a restore that stops: the files keep their first ones.
fn unlink(made: &[PathBuf]) {
    for link in made {
        let _ = std::fs::remove_file(link);
    }
}

/// What became of the store a restore replaced.
#[derive(Debug, PartialEq, Eq)]
pub enum Replaced {
    /// There was none.
    Nothing,
    /// It opened, and is kept as one file here; no later restore removes or overwrites it.
    Kept(PathBuf),
    /// It did not open with the key (damaged, or under another key): kept here as it was, its logs beside it, and no
    /// later restore touches it.
    Damaged(PathBuf),
}

/// A test seam: code to run in the instant before the backup is renamed to the store's name, where a process that dies
/// leaves whatever the restore has done so far (#2366).
#[cfg(test)]
pub(crate) mod before_swap {
    use std::cell::RefCell;

    type Hook = Box<dyn FnMut()>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    pub(crate) fn set(f: impl FnMut() + 'static) {
        HOOK.with(|h| *h.borrow_mut() = Some(Box::new(f)));
    }

    pub(super) fn run() {
        HOOK.with(|h| {
            if let Some(f) = h.borrow_mut().as_mut() {
                f();
            }
        });
    }
}

/// Replace the store at `db` with the backup at `backup`. The backup is checked first (it must open with `key`);
/// the store it replaces is folded into one file and kept beside it as `<db>.before-restore` (then `-2` and so on),
/// still encrypted, so a mistaken restore can be undone. The backup is renamed over the store's name, which therefore
/// holds a store at every step (#2366). A current store that cannot be read is what a restore is for: it is not folded but
/// kept as it is, with its logs, as `<db>.damaged` (#2365). Refused while anyone else has the store open: they would
/// go on reading and writing the replaced file. A refused restore changes nothing.
///
/// `swapped` runs once the backup has the store's name, with the directory lock (given to it) still held, so what it
/// forgets about the replaced store is gone before anyone else can open the new one (#2961). It does not run for a
/// restore that fails or dies before that.
pub fn restore_backup(
    db: &Path,
    backup: &Path,
    key: &Key,
    swapped: &dyn Fn(&File),
) -> Result<Replaced> {
    let restoring = sidecar(db, ".restoring");
    let lock = lock_dir(db)?;
    let _ = std::fs::remove_file(&restoring);
    let outcome = (|| -> Result<Replaced> {
        std::fs::copy(backup, &restoring).map_err(|e| io("reading the backup", e))?;
        check_opens(&restoring, key)?;
        // the contents reach the disk before the rename that gives them the store's name (#2568)
        flush_file(&restoring)?;
        // `_held` keeps everyone else off the replaced store until the backup is in place
        let (replaced, _held, made) = if db.exists() {
            set_aside(db, key)?
        } else if ["-wal", "-journal"]
            .iter()
            .any(|ext| std::fs::metadata(sidecar(db, ext)).is_ok_and(|m| m.len() > 0))
        {
            // SQLite would apply it to the backup, and whoever wrote it may still be running
            return Err(not_restored(ORPHAN_LOG));
        } else {
            (Replaced::Nothing, None, None)
        };
        // the second name is on disk before the first one is taken over
        flush_names(&lock);
        #[cfg(test)]
        before_swap::run();
        std::fs::rename(&restoring, db).map_err(|e| {
            unlink(made.as_slice());
            io("putting the backup in place", e)
        })?;
        flush_names(&lock);
        swapped(&lock);
        Ok(replaced)
    })();
    if outcome.is_err() {
        let _ = std::fs::remove_file(&restoring);
    }
    outcome
}

/// Put the backup at `backup` where there is no store, as the store of `key`, with the key stored as one step (#2367).
/// The order survives a death at any instant: the backup is copied and checked first (nothing changed if it fails);
/// then `pending` stores the key under a second name (the `-next` one that a rotation uses); the copy is renamed to the
/// store's name; then `promote` makes the key the main one. A death before the rename leaves a second key and no store
/// (harmless: the retry takes its place); a death after it leaves a store whose key is under the second name, which
/// the next open finishes (`custody::open_store`). At no instant is there a store without a key anywhere, or a key
/// that is the main one for a store that is not there. `swapped` is as in `restore_backup`, run before `promote`.
/// Refused, with nothing changed, where anything is at the store's name or a log of one is left. The caller proved the
/// code; this checks the backup again under the lock.
pub fn restore_backup_onto_nothing(
    db: &Path,
    backup: &Path,
    key: &Key,
    pending: &dyn Fn() -> anyhow::Result<()>,
    undo_pending: &dyn Fn(),
    promote: &dyn Fn() -> anyhow::Result<()>,
    swapped: &dyn Fn(&File),
) -> Result<()> {
    let restoring = sidecar(db, ".restoring");
    let lock = lock_dir(db)?;
    let _ = std::fs::remove_file(&restoring);
    let outcome = (|| -> Result<()> {
        std::fs::copy(backup, &restoring).map_err(|e| io("reading the backup", e))?;
        check_opens(&restoring, key)?;
        // the contents reach the disk before the rename that gives them the store's name (#2568)
        flush_file(&restoring)?;
        if std::fs::symlink_metadata(db).is_ok() {
            return Err(not_restored(
                "restoring the store: nothing was restored: something is at the store's name now; restore is not used to replace a store",
            ));
        }
        if ["-wal", "-journal", "-shm"]
            .iter()
            .any(|ext| std::fs::symlink_metadata(sidecar(db, ext)).is_ok())
        {
            return Err(not_restored(ORPHAN_LOG));
        }
        pending().map_err(|e| io("storing the key", e))?;
        flush_names(&lock);
        #[cfg(test)]
        before_swap::run();
        if let Err(e) = std::fs::rename(&restoring, db) {
            undo_pending();
            return Err(io("putting the backup in place", e));
        }
        flush_names(&lock);
        swapped(&lock);
        promote().map_err(|e| io("storing the key", e))
    })();
    if outcome.is_err() {
        let _ = std::fs::remove_file(&restoring);
    }
    outcome
}

/// What `set_aside` did: what becomes of the store, the connection that holds it alone, and the second name to take
/// back if the swap fails (a damaged store's names stay: its logs are only under them).
type SetAside = (Replaced, Option<Connection>, Option<PathBuf>);

/// Give the current store the name it is kept under, holding it alone: the connection returned keeps it so.
fn set_aside(db: &Path, key: &Key) -> Result<SetAside> {
    // an empty file is not given to SQLite first, which removes the log beside one
    let held = match is_empty_file(db) {
        true => None,
        false => match hold_alone(db, key) {
            Ok(held) => Some(held),
            Err(NotHeld::Unreadable(_)) if !is_plaintext(db) => None,
            Err(NotHeld::Unreadable(why) | NotHeld::Refused(why)) => return Err(why),
        },
    };
    let Some(held) = held else {
        return set_aside_damaged(db);
    };
    // its log is folded in, so the kept copy is whole
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(sidecar(db, ext));
    }
    let (aside, made) = keep_before_restore(db)?;
    Ok((Replaced::Kept(aside), Some(held), made))
}

/// `set_aside` for a store that cannot be opened: the file and its logs keep second names, and nothing is folded.
fn set_aside_damaged(db: &Path) -> Result<SetAside> {
    // the second names come first: SQLite removes the log beside an empty file as soon as it reads it
    let (aside, made) = keep_damaged(db)?;
    let held = hold_damaged_alone(db).inspect_err(|_| unlink(&made))?;
    // the logs have their second names; left here they would be applied to the backup
    for ext in ["-wal", "-shm", "-journal"] {
        match std::fs::remove_file(sidecar(db, ext)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(io("clearing the damaged store's log", e));
            }
            _ => {}
        }
    }
    Ok((Replaced::Damaged(aside), Some(held), None))
}

#[cfg(test)]
mod leftover_tests;
#[cfg(test)]
mod restore_crash_tests;
#[cfg(test)]
mod restore_damaged_tests;
#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod tests;

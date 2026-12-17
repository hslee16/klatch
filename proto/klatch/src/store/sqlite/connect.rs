//! Opening the encrypted store: the key, the pragmas, the schema check and the retry on contention.

use super::schema::{SCHEMA, has_table, user_version};
use super::{SCHEMA_VERSION, SqliteStore, schema};
use crate::domain::{Error, Result, shown, shown_path};
use crate::keys::Key;
use crate::store::Census;
use rusqlite::Connection;
use rusqlite::config::DbConfig;
use std::path::Path;
use std::time::Duration;

/// What `unlock` says when SQLite answers "not a database": the key is wrong, or the file is no encrypted store.
const WRONG_KEY_MESSAGE: &str =
    "cannot open the store: wrong key, or the file is not an encrypted klatch store";

/// What an open says when the store file is empty and a log is beside it (#2460).
const EMPTY_STORE_WITH_LOG_MESSAGE: &str =
    "store file is empty but its log is not; run `klatch doctor`, then `klatch admin restore`";

/// An empty store file with a non-empty `-wal` beside it is a truncation, not a new store: SQLite would remove the log
/// of an empty database and klatch would then create a schema over the loss. Refuse before anything is opened.
fn refuse_empty_store_with_log(path: &Path) -> Result<()> {
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    let empty = std::fs::metadata(path).is_ok_and(|m| m.len() == 0);
    let has_log = std::fs::metadata(&wal).is_ok_and(|m| m.len() > 0);
    if empty && has_log {
        return Err(Error::Backend(shown(EMPTY_STORE_WITH_LOG_MESSAGE)));
    }
    Ok(())
}

/// A rusqlite error as a store error. SQLite writes the file path into the text of an open failure ("unable to open
/// database file: <path>"), and the path may come from a flag, an environment variable or a file name, so the whole text
/// goes through `shown` (#1811): no control, bidi or invisible character reaches a terminal or a log. A plain message
/// of printable ASCII is unchanged.
pub(super) fn be(e: rusqlite::Error) -> Error {
    match &e {
        rusqlite::Error::SqliteFailure(f, _)
            if matches!(
                f.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            ) =>
        {
            Error::Busy(shown(e.to_string()))
        }
        _ => Error::Backend(shown(e.to_string())),
    }
}

/// `path` as an SQLite URI that opens it as a file nothing changes. Every byte that is not plainly a path character
/// is escaped, so a `?`, `#` or `%` in a name stays part of the name.
pub(super) fn immutable_uri(path: &Path) -> String {
    let mut uri = String::from("file:");
    if path.is_absolute() {
        uri.push_str("//");
    }
    for &b in path.as_os_str().as_encoded_bytes() {
        if b.is_ascii_alphanumeric() || b"/._-".contains(&b) {
            uri.push(char::from(b));
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri.push_str("?immutable=1");
    uri
}

/// Run `op` again after a short, growing pause for as long as it fails with `Error::Busy` and `busy` has not run out;
/// any other result, or a Busy after the limit, is returned as it is. Split from `open_with_timeout` so a test can
/// drive it with an `op` that is busy on demand.
pub(super) fn retry_while_busy<T>(busy: Duration, mut op: impl FnMut() -> Result<T>) -> Result<T> {
    let deadline = std::time::Instant::now() + busy;
    let mut attempt: u64 = 0;
    loop {
        match op() {
            Err(Error::Busy(_)) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(backoff_ms(
                    attempt,
                    std::process::id(),
                )));
                attempt += 1;
            }
            other => return other,
        }
    }
}

/// The pause before retry number `attempt` (from 0): 2 ms doubling to a cap of 50 ms, plus a jitter of 0 to 4 ms that
/// depends on the process and the attempt, so processes that collided do not collide again in step.
pub(super) fn backoff_ms(attempt: u64, pid: u32) -> u64 {
    let step = (2u64 << attempt.min(4)).min(50);
    let jitter = (u64::from(pid) * 7 + attempt * 13) % 5;
    step + jitter
}

impl SqliteStore {
    /// Whether `e`, from a read-only helper or `open`, is SQLite saying "not a database" (a wrong key, or no
    /// encrypted store), as opposed to a file it could not open, a locked store or a busy one (#1701).
    pub fn is_wrong_key_error(e: &Error) -> bool {
        matches!(e, Error::Backend(m) if m == WRONG_KEY_MESSAGE)
    }

    /// Open the encrypted store at `path` with `key`, with the default five second wait for another writer. There
    /// is no way to open a file without a key: the store is encrypted at rest (R32).
    pub fn open(path: &Path, key: &Key) -> Result<Self> {
        Self::open_with_timeout(path, key, Duration::from_secs(5))
    }

    /// Open with an explicit limit on how long a write waits for another writer. Past the limit the
    /// write fails with `Error::Busy` and leaves nothing behind; it never hangs.
    pub fn open_with_timeout(path: &Path, key: &Key, busy: Duration) -> Result<Self> {
        // Switching a fresh database to WAL and creating its schema can collide with other first-time
        // openers in a way SQLite's own busy handler does not cover, so the whole open is retried on
        // contention, with a small backoff, until the limit.
        retry_while_busy(busy, || Self::try_open(path, key, busy))
    }

    /// The connection every read-only probe uses (#1709): opened with `SQLITE_OPEN_READ_ONLY`, so it cannot write and
    /// cannot create the file. A database that this user's modes make read-only and that has no `-wal` is opened as
    /// immutable (#2386): otherwise SQLite makes `-wal` and `-shm` with the database's read-only mode, and they keep
    /// the store unwritable after the database is made writable again. With no `-wal` the file holds every commit.
    pub(super) fn open_probe(path: &Path) -> Result<Connection> {
        use rusqlite::OpenFlags;
        let mut wal = path.as_os_str().to_os_string();
        wal.push("-wal");
        let mut name = path.to_path_buf();
        let mut flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
        if crate::store::modes::denied_by_mode(path) && !Path::new(&wal).exists() {
            name = immutable_uri(path).into();
            flags |= OpenFlags::SQLITE_OPEN_URI;
        }
        crate::store::sqlcipher_ready();
        Connection::open_with_flags(name, flags).map_err(be)
    }

    /// The schema version of the store (#2386), for `klatch doctor`: read-only, no migration.
    pub fn read_schema_version(path: &Path, key: &Key) -> Result<i64> {
        let conn = Self::open_probe(path)?;
        // a writer holding the store for a moment is waited for, as in `read_policy_has` (#1701)
        conn.busy_timeout(Duration::from_millis(1000)).map_err(be)?;
        Self::unlock(&conn, key)?;
        user_version(&conn)
    }

    /// Row counts of the tables that only grow: live messages (tombstones left by archiving are not counted), the
    /// audit log, refusals and claim notes. Read-only (#487), opened without write access: no migration, no journal
    /// switch, no store file created, though SQLite may make `-wal` and `-shm` beside a WAL store it reads (#1701);
    /// a table the store does not have yet counts as 0.
    pub fn read_growth(path: &Path, key: &Key) -> Result<Vec<(&'static str, i64)>> {
        let conn = Self::open_probe(path)?;
        Self::unlock(&conn, key)?;
        let mut out = Vec::new();
        for (label, table, filter) in [
            ("messages", "messages", " WHERE kind IS NOT 'archived'"),
            ("audit", "admin_audit", ""),
            ("refusals", "refusals", ""),
            ("claim notes", "claim_notes", ""),
        ] {
            let has: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [table],
                    |r| r.get(0),
                )
                .map_err(be)?;
            let n = if has == 0 {
                0
            } else {
                conn.query_row(&format!("SELECT COUNT(*) FROM {table}{filter}"), [], |r| {
                    r.get(0)
                })
                .map_err(be)?
            };
            out.push((label, n));
        }
        Ok(out)
    }

    /// The count of `action` entries of the audit since `since`, and of the distinct terminals among them (#1310), for
    /// `klatch doctor`. Read-only; counts only.
    pub fn read_audit_census(path: &Path, key: &Key, q: &Census) -> Result<(u64, u64)> {
        use super::api::policy::{census_from_row, census_params, census_sql};
        if q.targets.is_empty() {
            return Ok((0, 0));
        }
        let conn = Self::open_probe(path)?;
        Self::unlock(&conn, key)?;
        let has: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='admin_audit'",
                [],
                |r| r.get(0),
            )
            .map_err(be)?;
        if has == 0 {
            return Ok((0, 0));
        }
        conn.query_row(
            &census_sql(q.targets.len()),
            rusqlite::params_from_iter(census_params(q)),
            census_from_row,
        )
        .map_err(be)
    }

    /// The member, issue time, expiry and cap of every credential not revoked (#2864, #2947), for `klatch doctor`: a read-only connection;
    /// the token hash is never read. A store with no credentials table has none.
    pub fn read_credential_ends(path: &Path, key: &Key) -> Result<Vec<(String, i64, i64, i64)>> {
        let conn = Self::open_probe(path)?;
        conn.busy_timeout(Duration::from_millis(1000)).map_err(be)?;
        Self::unlock(&conn, key)?;
        let has: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='credentials'",
                [],
                |r| r.get(0),
            )
            .map_err(be)?;
        if has == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare(
                "SELECT member,issued,expires,cap FROM credentials WHERE revoked=0 ORDER BY member",
            )
            .map_err(be)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(be)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(be)
    }

    /// The member, expiry and newest issue audit detail of every credential not revoked (#2853), for `klatch doctor`:
    /// a read-only connection; the token hash is never read. A store with no credentials table has none.
    pub fn read_credential_issues(
        path: &Path,
        key: &Key,
    ) -> Result<Vec<(String, i64, Option<String>)>> {
        let conn = Self::open_probe(path)?;
        conn.busy_timeout(Duration::from_millis(1000)).map_err(be)?;
        Self::unlock(&conn, key)?;
        let has: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('credentials','admin_audit')",
                [],
                |r| r.get(0),
            )
            .map_err(be)?;
        if has < 2 {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare(
                "SELECT c.member,c.expires,(SELECT a.detail FROM admin_audit a WHERE a.action='issue-credential' \
                 AND a.target=c.member ORDER BY a.id DESC LIMIT 1) FROM credentials c WHERE c.revoked=0 \
                 ORDER BY c.member",
            )
            .map_err(be)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(be)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(be)
    }

    /// Whether the policy table holds `key` (#1262), for `klatch doctor`: a read-only connection, one indexed lookup,
    /// and the value is never brought back.
    pub fn read_policy_has(path: &Path, key: &Key, policy_key: &str) -> Result<bool> {
        let conn = Self::open_probe(path)?;
        // a writer holding the store for a moment is waited for, not reported as a failure (#1701)
        conn.busy_timeout(Duration::from_millis(1000)).map_err(be)?;
        Self::unlock(&conn, key)?;
        let has: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='policy'",
                [],
                |r| r.get(0),
            )
            .map_err(be)?;
        if has == 0 {
            return Ok(false);
        }
        conn.query_row(
            "SELECT COUNT(*) FROM policy WHERE key=?1",
            [policy_key],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
        .map_err(be)
    }

    /// Every member's last reported permission mode, read from the file without opening it for writing: no
    /// migration, no journal switch (#1701: `-wal` and `-shm` may appear beside a WAL store). A store from before the
    /// table existed has no modes yet.
    pub fn read_member_modes(path: &Path, key: &Key) -> Result<Vec<(String, String, i64)>> {
        let conn = Self::open_probe(path)?;
        Self::unlock(&conn, key)?;
        let has_table: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='member_mode'",
                [],
                |r| r.get(0),
            )
            .map_err(be)?;
        if has_table == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare("SELECT member,mode,ts FROM member_mode ORDER BY member")
            .map_err(be)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(be)?;
        rows.collect::<std::result::Result<_, _>>().map_err(be)
    }

    pub(super) fn try_open(path: &Path, key: &Key, busy: Duration) -> Result<Self> {
        // a database this user cannot write is refused before SQLite touches it: SQLite would make `-wal` and `-shm`
        // with its read-only mode, and they would keep the store unwritable after it is made writable (#2538)
        if path.is_file() && crate::store::modes::denied_by_mode(path) {
            return Err(Error::Backend(format!(
                "the store {} is not writable by this user (its mode is read-only); `klatch doctor` names what to chmod",
                shown_path(path)
            )));
        }
        refuse_empty_store_with_log(path)?;
        // the file is made 0600 before SQLite makes it, so it and its sidecar files are never open to others (#2148)
        crate::store::sqlcipher_ready();
        crate::store::modes::precreate_private(path);
        let conn = Connection::open(path).map_err(be)?;
        // a connection that cannot read the store must not write its log into the file when it closes: the log may be
        // all that is left of a damaged store. Checkpointing on close is deferred until the first successful read (#2667).
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .map_err(be)?;
        Self::unlock(&conn, key)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)
            .map_err(be)?;
        conn.busy_timeout(busy).map_err(be)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(be)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(be)?;
        // sorting and indexing spill to memory, never to a temporary file (R37)
        conn.pragma_update(None, "temp_store", "MEMORY")
            .map_err(be)?;
        let store = Self::init(conn)?;
        // a store made by an older klatch has world-readable files; the files klatch owns are tightened on open
        crate::store::modes::tighten_store_files(path);
        Ok(store)
    }

    /// Apply the key and check it: this must be the first thing done on a connection. Refuses a build that has no
    /// SQLCipher (the key pragma would be ignored and the file would be plaintext) and a key that does not open the
    /// file, without changing anything and without putting the key in the message.
    pub(super) fn unlock(conn: &Connection, key: &Key) -> Result<()> {
        conn.pragma_update(None, "key", key.sqlcipher_pragma().as_str())
            .map_err(be)?;
        let version: String = conn
            .query_row("PRAGMA cipher_version", [], |r| r.get(0))
            .unwrap_or_default();
        if version.is_empty() {
            return Err(Error::Backend(
                "this build has no SQLCipher, so it cannot keep a store encrypted".into(),
            ));
        }
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map(|_| ())
        .map_err(|e| match &e {
            rusqlite::Error::SqliteFailure(f, _)
                if matches!(f.code, rusqlite::ErrorCode::NotADatabase) =>
            {
                Error::Backend(WRONG_KEY_MESSAGE.into())
            }
            _ => be(e),
        })
    }

    /// Re-encrypt the whole store under `new`, in place. The old key stops working. Other open connections keep their
    /// old key and fail until they reopen, so rotate when nothing else is using the store.
    pub fn rekey(&self, new: &Key) -> Result<()> {
        self.conn
            .pragma_update(None, "rekey", new.sqlcipher_pragma().as_str())
            .map_err(be)
    }

    /// The SQLCipher version this store runs on.
    pub fn cipher_version(&self) -> Result<String> {
        self.conn
            .query_row("PRAGMA cipher_version", [], |r| r.get(0))
            .map_err(be)
    }

    /// An unencrypted in-memory store, for tests: it is never written to disk.
    pub fn open_in_memory() -> Result<Self> {
        crate::store::sqlcipher_ready();
        Self::init(Connection::open_in_memory().map_err(be)?)
    }

    pub(super) fn init(conn: Connection) -> Result<Self> {
        // The version is re-checked inside the write lock so two processes opening an old
        // database at once cannot both migrate it.
        conn.execute_batch("BEGIN IMMEDIATE").map_err(be)?;
        let outcome = (|| -> Result<()> {
            let version = user_version(&conn)?;
            if version > SCHEMA_VERSION {
                return Err(Error::Backend(format!(
                    "this store was written by a newer klatch (schema {version}, this one knows {SCHEMA_VERSION}); upgrade klatch instead of opening it with an older one"
                )));
            }
            if version < SCHEMA_VERSION {
                if version == 0 && !has_table(&conn, "messages")? {
                    conn.execute_batch(SCHEMA).map_err(be)?;
                } else {
                    schema::migrate(&conn, version)?;
                }
                conn.pragma_update(None, "user_version", SCHEMA_VERSION)
                    .map_err(be)?;
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => conn.execute_batch("COMMIT").map_err(be)?,
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        // Outside the transaction and best effort: without the index every query answers the same, only slower, so
        // a store that cannot take it now (another writer, a full disk) still opens and the next open tries again.
        // When the index exists this reads the schema and writes nothing.
        let _ = conn.execute_batch(schema::WORD_INDEX_SQL);
        let _ = conn.execute_batch(schema::DELIVERY_INDEX_SQL);
        let ask_exits = super::ask_exit::ensure(&conn);
        Ok(Self {
            conn,
            ask_exits,
            labels: std::cell::RefCell::default(),
            claim_record_errors: std::cell::Cell::default(),
            claim_lapses_dropped: std::cell::Cell::default(),
            audit_flush_errors: std::cell::Cell::default(),
            deferred_audit: std::cell::RefCell::default(),
            audit_rows_dropped: std::cell::Cell::default(),
            throttled: std::cell::RefCell::default(),
            rollback_errors: std::cell::Cell::default(),
            generation_raised: std::cell::Cell::default(),
            after_generation: std::cell::OnceCell::new(),
            owns_txn: std::cell::Cell::default(),
            read_only_txn: std::cell::Cell::default(),
            #[cfg(test)]
            fail_rollbacks: std::cell::Cell::default(),
            #[cfg(test)]
            fail_summaries: std::cell::Cell::default(),
            #[cfg(test)]
            selects: std::cell::Cell::default(),
            #[cfg(test)]
            before_note_session: std::cell::RefCell::default(),
        })
    }
}

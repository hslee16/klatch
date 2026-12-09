//! Retention and the archive files: `retention`, `archive`, `restore-archive` and `archives`.

use super::keys::KeyCtx;
use super::route::ArchiveAct;
use super::*;
use klatch::domain::{shown, shown_path};
use klatch::keys::Key;
use std::path::{Path, PathBuf};

pub(super) fn archive_command(ctx: &KeyCtx, act: ArchiveAct) -> Result<()> {
    match act {
        ArchiveAct::Retention { room, days } => retention(ctx, &room, &days),
        ArchiveAct::Archive { room, all_rooms } => archive(ctx, room, all_rooms),
        ArchiveAct::RestoreArchive { file } => restore_archive(ctx, &file),
        ArchiveAct::Archives => archives(ctx),
    }
}

fn archive_dir(db: &Path) -> PathBuf {
    db.with_file_name("archive")
}

/// The longest retention that can be set: a hundred years. `off` keeps messages for good.
const MAX_RETENTION_DAYS: i64 = 36_500;

/// DAYS as a whole number from 1 to `MAX_RETENTION_DAYS`.
fn parse_days(days: &str) -> Result<i64> {
    days.parse()
        .ok()
        .filter(|n| (1..=MAX_RETENTION_DAYS).contains(n))
        .ok_or_else(|| {
            anyhow::anyhow!("days must be a whole number from 1 to {MAX_RETENTION_DAYS}, or off")
        })
}

fn retention(ctx: &KeyCtx, room: &str, days: &str) -> Result<()> {
    let store = custody::open_store(ctx.db)?;
    let key = format!("retention:{room}");
    if days == "off" {
        store.policy_set(&key, None, now())?;
        ctx.note("retention", &format!("{room} off"))?;
        println!("retention for {room} removed");
        return Ok(());
    }
    let n = parse_days(days)?;
    store.policy_set(&key, Some(&n.to_string()), now())?;
    ctx.note("retention", &format!("{room} {n} days"))?;
    println!("messages of {room} older than {n} days will be archived by `klatch admin archive`");
    Ok(())
}

fn restore_archive(ctx: &KeyCtx, file: &Path) -> Result<()> {
    let store = custody::open_store(ctx.db)?;
    let key = ctx.key_or("this store has no key; nothing to restore into")?;
    let n = store.restore_archive(file, &key)?;
    ctx.note("restore-archive", &super::keys::audit_path(file))?;
    println!("{}", restored_line(n, file));
    Ok(())
}

fn archives(ctx: &KeyCtx) -> Result<()> {
    let dir = archive_dir(ctx.db);
    match custody::current_key(ctx.db)? {
        Some(key) => list_archive_files(&dir, &key),
        None if !dir.exists() => {
            println!("{}", no_archives_line(&dir));
            Ok(())
        }
        None => bail!("{}", key_missing_line(&dir)),
    }
}

pub(super) fn restored_line(n: usize, file: &Path) -> String {
    format!("restored {n} messages from {}", shown_path(file))
}

pub(super) fn no_archives_line(dir: &Path) -> String {
    format!("no archives in {}", shown_path(dir))
}

pub(super) fn key_missing_line(dir: &Path) -> String {
    format!(
        "{} exists but the store key is missing, so no file can be checked; see `klatch admin recover`",
        shown_path(dir)
    )
}

pub(super) fn archived_line(room: &str, n: usize, file: &Path) -> String {
    format!("{room}: archived {n} messages to {}", shown_path(file))
}

/// The days of retention for a room: its own setting, else the `*` one. A stored value outside the range `retention`
/// accepts (an older build or an import could leave one) is an error, never a number to archive by (#2373).
fn retention_days(store: &SqliteStore, room: &str) -> Result<Option<i64>> {
    let (of, stored) = match store.policy_get(&format!("retention:{room}"))? {
        Some(d) => (room, Some(d)),
        None => ("*", store.policy_get("retention:*")?),
    };
    let Some(stored) = stored else {
        return Ok(None);
    };
    if let Ok(n) = parse_days(&stored) {
        return Ok(Some(n));
    }
    let arg = if of == "*" { "'*'" } else { of };
    bail!(
        "the stored retention \"{}\" of {} is not a number of days from 1 to {MAX_RETENTION_DAYS}; nothing was \
         archived; set it again: klatch admin retention {} <days>",
        shown(&stored),
        shown(of),
        shown(arg)
    )
}

/// The time before which a message is older than `days` at `at`; never a wrapped number, and never `at` or later.
fn cutoff(at: i64, days: i64) -> Result<i64> {
    Some(days)
        .filter(|n| *n >= 1)
        .and_then(|n| n.checked_mul(86_400))
        .and_then(|secs| at.checked_sub(secs))
        .ok_or_else(|| anyhow::anyhow!("the days of retention are out of range"))
}

/// A character a file name may keep.
fn is_file_safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '.')
}

/// A room name made safe for a file name.
fn safe_file_stem(room: &str) -> String {
    room.chars()
        .map(|c| if is_file_safe(c) { c } else { '_' })
        .collect()
}

/// Make the archive directory, readable by the owner only.
fn ensure_private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// One `admin archive` run: the files it made so far and the messages moved.
struct ArchiveRun<'a> {
    ctx: &'a KeyCtx<'a>,
    store: SqliteStore,
    key: Key,
    dir: PathBuf,
    at: i64,
    total: usize,
    made: Vec<PathBuf>,
}

impl ArchiveRun<'_> {
    /// Archive one room's messages older than `days` into a file of its own.
    fn archive_room(&mut self, room: &str, days: i64) -> Result<()> {
        let before = cutoff(self.at, days)?;
        ensure_private_dir(&self.dir)?;
        let file = self
            .dir
            .join(format!("{}-{}.db", safe_file_stem(room), self.at));
        match self.store.archive_before(room, before, &file, &self.key) {
            Ok(n) => {
                if n > 0 {
                    println!("{}", archived_line(room, n, &file));
                    self.total += n;
                    self.made.push(file);
                }
                Ok(())
            }
            Err(e) => {
                self.settle_after_failure(file);
                Err(e.into())
            }
        }
    }

    /// The file may be in place even when a later step failed (a store re-keyed under this process); it must not be
    /// left under a key that is no longer the store's.
    fn settle_after_failure(&mut self, file: PathBuf) {
        self.made.extend(file.exists().then_some(file));
        let db = self.ctx.db;
        let _ = custody::settle_archive_keys(db, &custody::key_home(db), &self.key, &self.made);
    }

    /// End the run, `rooms` being how the rooms went: settle the keys and write the audit row, which a run that failed
    /// part way gets too, since the messages it had moved stay moved (#2566). A key rotation that finished while this
    /// ran never saw these files (#629); after a failed room `settle_after_failure` has done that already.
    fn finish(&self, rooms: Result<()>) -> Result<()> {
        let db = self.ctx.db;
        let ran = rooms.and_then(|()| {
            custody::settle_archive_keys(db, &custody::key_home(db), &self.key, &self.made)
                .map_err(Into::into)
        });
        let failed = if ran.is_err() {
            ", then the run failed"
        } else {
            ""
        };
        let noted = self
            .ctx
            .note("archive", &format!("{} messages{failed}", self.total));
        first_error(ran, noted)?;
        if self.total == 0 {
            println!("nothing is older than its retention");
        }
        Ok(())
    }
}

/// The error of the run, which an audit row that could not be written must not replace; that is said beside it.
fn first_error(ran: Result<()>, noted: Result<()>) -> Result<()> {
    if let (Err(_), Err(why)) = (&ran, &noted) {
        eprintln!("klatch: the audit row of this failed run was not written: {why}");
    }
    ran.and(noted)
}

/// The rooms to archive with their days, all read before any is moved, so a bad setting stops the whole run. A room
/// with no retention is skipped under `--all-rooms` and an error when it was named.
fn due_rooms(
    store: &SqliteStore,
    rooms: Vec<String>,
    all_rooms: bool,
) -> Result<Vec<(String, i64)>> {
    let mut due = Vec::new();
    for r in rooms {
        match retention_days(store, &r)? {
            Some(days) => due.push((r, days)),
            None if all_rooms => {}
            None => bail!(
                "{} has no retention; set one first: klatch admin retention {} <days>",
                shown(&r),
                shown(&r)
            ),
        }
    }
    Ok(due)
}

fn archive(ctx: &KeyCtx, room: Option<String>, all_rooms: bool) -> Result<()> {
    let store = custody::open_store(ctx.db)?;
    let key = ctx.key_or("this store has no key yet; nothing to archive")?;
    let rooms = if all_rooms {
        store.message_rooms()?
    } else {
        vec![room.unwrap_or_default()]
    };
    let mut run = ArchiveRun {
        ctx,
        dir: archive_dir(ctx.db),
        at: now(),
        total: 0,
        made: Vec::new(),
        store,
        key,
    };
    let moved = due_rooms(&run.store, rooms, all_rooms)?
        .into_iter()
        .try_for_each(|(r, days)| run.archive_room(&r, days));
    run.finish(moved)
}

/// What `admin archives` totals up over the files it lists.
#[derive(Default)]
pub(super) struct Totals {
    files: usize,
    messages: usize,
    bytes: u64,
    unusable: usize,
}

impl Totals {
    fn summary(&self) -> String {
        format!(
            "{} archive{}, {} messages, {} bytes, {} unusable; nothing is pruned automatically",
            self.files,
            if self.files == 1 { "" } else { "s" },
            self.messages,
            self.bytes,
            self.unusable
        )
    }
}

/// One archive file as its listing line, counted into `totals`.
pub(super) fn archive_line(a: &klatch::store::ArchiveInfo, at: i64, totals: &mut Totals) -> String {
    use klatch::store::ArchiveState;
    let days = |t: i64| format!("{}d ago", (at - t).max(0) / 86_400);
    let size = format!("{} bytes", a.bytes);
    match &a.state {
        ArchiveState::Ok {
            rooms,
            messages,
            oldest,
            newest,
        } => {
            totals.files += 1;
            totals.messages += messages;
            totals.bytes += a.bytes;
            format!(
                "{}\tok\t{}\t{messages} messages\toldest {}, newest {}\t{size}",
                shown_path(&a.path),
                rooms.join(","),
                days(*oldest),
                days(*newest)
            )
        }
        ArchiveState::Unreadable(why) => {
            totals.unusable += 1;
            format!("{}\tUNUSABLE\t{why}\t{size}", shown_path(&a.path))
        }
        ArchiveState::Partial => format!(
            "{}\tpartial\tleft by an interrupted archive; safe to remove\t{size}",
            shown_path(&a.path)
        ),
    }
}

/// `admin archives` (#487): one tab-separated line per file, then a total. Counts and ages only, never text. A file
/// that does not open, or whose pages fail the check, is shown as UNUSABLE with why and makes the exit status an error,
/// so a cron job notices; the listing still covers every other file first.
fn list_archive_files(dir: &Path, key: &Key) -> Result<()> {
    let found = klatch::store::list_archives(dir, key)?;
    if found.is_empty() {
        println!("{}", no_archives_line(dir));
        return Ok(());
    }
    let at = now();
    let mut totals = Totals::default();
    for a in &found {
        println!("{}", archive_line(a, at, &mut totals));
    }
    println!("{}", totals.summary());
    if totals.unusable > 0 {
        bail!(
            "{} archive file(s) cannot be used; restore them from a backup",
            totals.unusable
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_name_becomes_a_safe_file_stem() {
        assert_eq!(safe_file_stem("run.1/a b-c"), "run.1_a_b-c");
    }

    fn info(state: klatch::store::ArchiveState) -> klatch::store::ArchiveInfo {
        klatch::store::ArchiveInfo {
            path: PathBuf::from("/a/lobby-1.db"),
            bytes: 100,
            modified: None,
            state,
        }
    }

    #[test]
    fn the_summary_counts_and_pluralizes() {
        let t = Totals {
            files: 1,
            messages: 3,
            bytes: 100,
            unusable: 0,
        };
        assert_eq!(
            t.summary(),
            "1 archive, 3 messages, 100 bytes, 0 unusable; nothing is pruned automatically"
        );
        let t = Totals {
            files: 2,
            messages: 5,
            bytes: 7,
            unusable: 1,
        };
        assert_eq!(
            t.summary(),
            "2 archives, 5 messages, 7 bytes, 1 unusable; nothing is pruned automatically"
        );
    }

    #[test]
    fn a_good_archive_is_a_line_with_its_ages_and_is_counted() {
        let mut t = Totals::default();
        let line = archive_line(
            &info(klatch::store::ArchiveState::Ok {
                rooms: vec!["a".into(), "b".into()],
                messages: 3,
                oldest: 0,
                newest: 86_400 * 2,
            }),
            86_400 * 5,
            &mut t,
        );
        assert_eq!(
            line,
            "/a/lobby-1.db\tok\ta,b\t3 messages\toldest 5d ago, newest 3d ago\t100 bytes"
        );
        assert_eq!((t.files, t.messages, t.bytes, t.unusable), (1, 3, 100, 0));
    }

    #[test]
    fn an_unreadable_archive_is_marked_and_counted_unusable_and_a_partial_one_is_not_counted() {
        let mut t = Totals::default();
        let line = archive_line(
            &info(klatch::store::ArchiveState::Unreadable("bad pages".into())),
            0,
            &mut t,
        );
        assert_eq!(line, "/a/lobby-1.db\tUNUSABLE\tbad pages\t100 bytes");
        assert_eq!((t.files, t.messages, t.bytes, t.unusable), (0, 0, 0, 1));
        let line = archive_line(&info(klatch::store::ArchiveState::Partial), 0, &mut t);
        assert_eq!(
            line,
            "/a/lobby-1.db\tpartial\tleft by an interrupted archive; safe to remove\t100 bytes"
        );
        assert_eq!((t.files, t.unusable), (0, 1));
    }

    /// A rotation finished after this run read the key and before `finish`: the store and the keystore hold a newer key
    /// and the files this run made must follow it (#629), the ones it made and only those (a room with nothing old
    /// enough made none).
    #[test]
    fn finish_moves_the_files_this_run_made_to_a_key_that_replaced_its_own() {
        use super::super::command_tests::{Env, this_test};
        let Some(e) = Env::begin(this_test!(), "settle") else {
            return;
        };
        e.old_messages("lobby", 2);
        e.old_messages("young", 1);
        let ctx = KeyCtx {
            db: &e.db(),
            who: Principal::verified("human"),
        };
        let mut run = ArchiveRun {
            ctx: &ctx,
            store: e.store(),
            key: e.key(),
            dir: archive_dir(&e.db()),
            at: now(),
            total: 0,
            made: Vec::new(),
        };
        run.archive_room("lobby", 1).unwrap();
        run.archive_room("young", 36_500).unwrap();
        assert_eq!((run.total, run.made.len()), (2, 1));
        let newer = Key::generate().unwrap();
        run.store.rekey(&newer).unwrap();
        let kh = custody::key_home(&e.db());
        kh.source.put(&kh.name, &newer).unwrap();
        run.finish(Ok(())).unwrap();
        let listed = klatch::store::list_archives(&e.archive_dir(), &newer).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(matches!(
            listed[0].state,
            klatch::store::ArchiveState::Ok { messages: 2, .. }
        ));
    }

    /// The rooms went through and the files could not follow a newer key: the run fails, and the audit still has the
    /// messages it moved (#2566).
    #[test]
    fn a_run_whose_files_cannot_follow_a_newer_key_is_still_audited() {
        use super::super::command_tests::{Env, this_test};
        let Some(e) = Env::begin(this_test!(), "settle-refused") else {
            return;
        };
        e.old_messages("lobby", 2);
        let ctx = KeyCtx {
            db: &e.db(),
            who: Principal::verified("human"),
        };
        let mut run = ArchiveRun {
            ctx: &ctx,
            store: e.store(),
            key: e.key(),
            dir: archive_dir(&e.db()),
            at: now(),
            total: 0,
            made: Vec::new(),
        };
        run.archive_room("lobby", 1).unwrap();
        std::fs::write(&run.made[0], b"not an archive").unwrap();
        let newer = Key::generate().unwrap();
        run.store.rekey(&newer).unwrap();
        let kh = custody::key_home(&e.db());
        kh.source.put(&kh.name, &newer).unwrap();
        run.finish(Ok(())).unwrap_err();
        let rows = e.store().audit_log(10).unwrap();
        let details: Vec<&str> = rows.iter().map(|r| r.detail.as_str()).collect();
        assert_eq!(details, ["2 messages, then the run failed"]);
    }

    #[test]
    fn an_unwritten_audit_row_never_replaces_the_error_of_the_run() {
        let bad = |why: &str| -> Result<()> { Err(anyhow::anyhow!("{why}")) };
        let said = |r: Result<()>| r.unwrap_err().to_string();
        assert_eq!(said(first_error(bad("run"), bad("row"))), "run");
        assert_eq!(said(first_error(bad("run"), Ok(()))), "run");
        assert_eq!(said(first_error(Ok(()), bad("row"))), "row");
        assert!(first_error(Ok(()), Ok(())).is_ok());
    }

    /// A run that fails on its file (one is already there) still moves a file of its own that a finished rotation
    /// missed to the newer key, and says why it failed.
    #[test]
    fn a_failed_archive_still_settles_the_file_to_the_newer_key() {
        use super::super::command_tests::{Env, this_test};
        let Some(e) = Env::begin(this_test!(), "settle-failure") else {
            return;
        };
        e.old_messages("lobby", 2);
        e.old_messages("other", 1);
        let ctx = KeyCtx {
            db: &e.db(),
            who: Principal::verified("human"),
        };
        let at = now();
        let mut run = ArchiveRun {
            ctx: &ctx,
            store: e.store(),
            key: e.key(),
            dir: archive_dir(&e.db()),
            at,
            total: 0,
            made: Vec::new(),
        };
        // a whole archive, under the key this run holds, sits where this run's file for `lobby` would go
        ensure_private_dir(&run.dir).unwrap();
        let taken = run.dir.join(format!("lobby-{at}.db"));
        run.store
            .archive_before("other", at, &taken, &run.key)
            .unwrap();
        let newer = Key::generate().unwrap();
        run.store.rekey(&newer).unwrap();
        let kh = custody::key_home(&e.db());
        kh.source.put(&kh.name, &newer).unwrap();
        let err = run.archive_room("lobby", 1).unwrap_err().to_string();
        assert!(err.contains("already exists"), "{err}");
        let listed = klatch::store::list_archives(&e.archive_dir(), &newer).unwrap();
        assert!(matches!(
            listed[0].state,
            klatch::store::ArchiveState::Ok { messages: 1, .. }
        ));
    }

    #[test]
    fn retention_days_must_be_a_whole_number_of_at_least_one() {
        assert_eq!(parse_days("7").unwrap(), 7);
        assert!(parse_days("0").is_err());
        assert!(parse_days("x").is_err());
    }

    #[test]
    fn retention_days_stop_at_a_century() {
        assert_eq!(parse_days("1").unwrap(), 1);
        assert_eq!(parse_days("36500").unwrap(), 36_500);
        for over in ["36501", "200000000000000", "9223372036854775807", "-1"] {
            assert!(parse_days(over).is_err(), "{over}");
        }
    }

    #[test]
    fn a_cutoff_that_does_not_fit_is_an_error_and_never_wraps() {
        assert_eq!(cutoff(100_000, 1).unwrap(), 13_600);
        assert!(cutoff(100_000, i64::MAX).is_err());
        assert!(cutoff(100_000, 200_000_000_000_000).is_err());
        assert!(cutoff(i64::MIN, 1).is_err());
        assert!(cutoff(100_000, 0).is_err());
        assert!(cutoff(100_000, -5).is_err());
    }
}

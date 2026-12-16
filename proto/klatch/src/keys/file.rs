//! A key in a file readable only by its owner: the fallback where there is no keystore, and the way unattended
//! workers are keyed (a path handed over by the service manager or the parent, never the key itself).

use crate::domain::shown_path;
use crate::keys::source::check_name;
use crate::keys::{
    Error, Fault, KEY_LEN, Key, KeySource, fault_of, is_symlink_refusal, open_secret_file,
    read_secret,
};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// A failure on `path`, which came from a flag or an environment variable and is printed escaped (#1809).
fn at(path: &Path, e: &std::io::Error) -> Error {
    Error::Store(format!("{}: {e}", shown_path(path)))
}

/// The key in the open file `file`, which was opened from `path` (used only to say which file). The file is judged on
/// its descriptor: a regular file, owned by this user, that no other user can reach, holding exactly one key.
fn read_key_file(mut file: std::fs::File, path: &Path) -> Result<Key, Error> {
    match fault_of(&file).map_err(|e| at(path, &e))? {
        Some(Fault::NotRegular) => {
            return Err(Error::Bad(format!(
                "{} is not a regular file",
                shown_path(path)
            )));
        }
        Some(Fault::NotOurs) => {
            return Err(Error::Bad(format!(
                "{} is not owned by the user running klatch",
                shown_path(path)
            )));
        }
        // a key another user can read is no longer secret: refuse it instead of using it
        Some(Fault::Loose(mode)) => {
            return Err(Error::Bad(format!(
                "{} is readable by other users (mode {mode:o}); fix it with chmod 600",
                shown_path(path)
            )));
        }
        None => {}
    }
    // read into a buffer sized once and wiped on drop, then copied straight into the key's own wiped array (#2248)
    let bytes = read_secret(&mut file, KEY_LEN).map_err(|e| match e.kind() {
        // longer than a key: the same refusal as one that is shorter
        std::io::ErrorKind::InvalidData => {
            Error::Bad(format!("{} is not a {KEY_LEN}-byte key", shown_path(path)))
        }
        _ => at(path, &e),
    })?;
    Key::from_slice(&bytes)
        .ok_or_else(|| Error::Bad(format!("{} is not a {KEY_LEN}-byte key", shown_path(path))))
}

/// A name beside `path` that is this call's own: the process id, a counter and a random part.
fn temp_name(path: &Path) -> Result<PathBuf, getrandom::Error> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut r = [0u8; 8];
    getrandom::fill(&mut r)?;
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tag = format!(
        "{}-{n}-{:016x}.tmp",
        std::process::id(),
        u64::from_le_bytes(r)
    );
    Ok(path.with_extension(["key.", tag.as_str()].concat()))
}

/// A new temporary file beside `path`, owner-only from creation, under a name no other writer can hold: the process
/// id, a counter and a random part. `create_new` refuses a name that exists, so a collision is retried with another
/// name and an existing file is never opened, truncated or removed.
pub(super) fn create_temp(path: &Path) -> Result<(PathBuf, std::fs::File), Error> {
    create_temp_from(path, temp_name)
}

/// `create_temp` with the source of names given, so a test can make names collide (#2915).
fn create_temp_from(
    path: &Path,
    mut name: impl FnMut(&Path) -> Result<PathBuf, getrandom::Error>,
) -> Result<(PathBuf, std::fs::File), Error> {
    let mut last = None;
    for _ in 0..16 {
        let tmp = name(path)
            .map_err(|_| Error::Store("no random number for a temporary file name".to_string()))?;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
        {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(at(&tmp, &e)),
        }
    }
    let e = last.unwrap_or_else(|| std::io::Error::other("no free temporary name"));
    Err(at(path, &e))
}

pub struct FileKeys {
    dir: PathBuf,
}

impl FileKeys {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    fn path(&self, name: &str) -> Result<PathBuf, Error> {
        check_name(name)?;
        Ok(self.dir.join(format!("{name}.key")))
    }

    fn ensure_dir(&self) -> Result<(), Error> {
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| {
                std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700))
            })
            .map_err(|e| at(&self.dir, &e))
    }
}

impl KeySource for FileKeys {
    fn counter_dir(&self) -> Option<&Path> {
        Some(&self.dir)
    }
    fn get(&self, name: &str) -> Result<Option<Key>, Error> {
        let path = self.path(name)?;
        // opened once, never through a symbolic link and without blocking; everything after is judged on this
        // descriptor, not on the path, so what is checked is what is read (#2252)
        let file = match open_secret_file(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if is_symlink_refusal(&e) => {
                // not "missing": that would let a command make a key and replace the link
                return Err(Error::Bad(format!(
                    "{} is a symbolic link; a key file must be the file itself",
                    shown_path(&path)
                )));
            }
            Err(e) => return Err(at(&path, &e)),
        };
        read_key_file(file, &path).map(Some)
    }

    fn put(&self, name: &str, key: &Key) -> Result<(), Error> {
        let path = self.path(name)?;
        self.ensure_dir()?;
        // written beside the target with the final mode from the first byte, then renamed over it, so there is no
        // moment with a readable file and a crash leaves either the old key or the new one. The temporary name is
        // this call's own (process id, a counter and a random part), made with create_new, so a concurrent writer
        // of the same key never shares it and nothing here removes a file this call did not create (#2370)
        let (tmp, mut file) = create_temp(&path)?;
        let written = file
            .write_all(key.expose())
            .and_then(|()| file.sync_all())
            .map_err(|e| at(&tmp, &e));
        drop(file);
        let done = written.and_then(|()| std::fs::rename(&tmp, &path).map_err(|e| at(&path, &e)));
        if done.is_err() {
            // only the file this call created
            let _ = std::fs::remove_file(&tmp);
        }
        done
    }

    fn delete(&self, name: &str) -> Result<(), Error> {
        let path = self.path(name)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(at(&path, &e)),
        }
    }

    fn describe(&self) -> &'static str {
        "file"
    }

    fn older_copy_place(&self) -> &'static str {
        "key file"
    }
}

#[cfg(test)]
mod survivor_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn dir(tag: &str) -> crate::store::test_dir::TestDir {
        crate::store::test_dir::TestDir::new(&format!("keys-{tag}"))
    }

    #[test]
    fn a_key_round_trips_and_a_missing_one_is_none() {
        let d = dir("rt");
        let src = FileKeys::new(&d);
        assert!(src.get("store").unwrap().is_none());
        let k = Key::generate().unwrap();
        src.put("store", &k).unwrap();
        assert_eq!(src.get("store").unwrap().unwrap(), k);
    }

    #[test]
    fn the_directory_is_0700_and_the_file_0600() {
        let d = dir("modes");
        let src = FileKeys::new(&d);
        src.put("store", &Key::generate().unwrap()).unwrap();
        let dm = std::fs::metadata(&d).unwrap().mode() & 0o777;
        let fm = std::fs::metadata(d.join("store.key")).unwrap().mode() & 0o777;
        assert_eq!((dm, fm), (0o700, 0o600));
    }

    #[test]
    fn a_key_file_other_users_can_read_is_refused() {
        let d = dir("loose");
        let src = FileKeys::new(&d);
        src.put("store", &Key::generate().unwrap()).unwrap();
        std::fs::set_permissions(d.join("store.key"), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        let err = src.get("store").unwrap_err().to_string();
        assert!(
            err.contains("readable by other users") && err.contains("chmod 600"),
            "{err}"
        );
    }

    #[test]
    fn a_file_that_is_not_a_key_is_refused_without_printing_it() {
        let d = dir("short");
        let src = FileKeys::new(&d);
        src.put("store", &Key::generate().unwrap()).unwrap();
        std::fs::write(d.join("store.key"), b"too short").unwrap();
        std::fs::set_permissions(d.join("store.key"), std::fs::Permissions::from_mode(0o600))
            .unwrap();
        let err = src.get("store").unwrap_err().to_string();
        assert!(
            err.contains("not a 32-byte key") && !err.contains("too short"),
            "{err}"
        );
    }

    #[test]
    fn replacing_a_key_leaves_no_temporary_file_and_deleting_removes_it() {
        let d = dir("rot");
        let src = FileKeys::new(&d);
        src.put("store", &Key::generate().unwrap()).unwrap();
        let new = Key::generate().unwrap();
        src.put("store", &new).unwrap();
        assert_eq!(src.get("store").unwrap().unwrap(), new);
        let names: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["store.key".to_string()]);
        src.delete("store").unwrap();
        assert!(src.get("store").unwrap().is_none());
        src.delete("store").unwrap();
    }

    #[test]
    fn concurrent_puts_of_one_key_all_succeed_and_never_expose_a_short_file() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Barrier};
        let d = dir("race");
        let dir_path = d.to_path_buf();
        let key = Key::from_slice(&[7u8; KEY_LEN]).unwrap();
        // a first put, so the reader only ever sees a complete file or none
        FileKeys::new(&dir_path).put("store", &key).unwrap();
        let writers = 4;
        let rounds = 300;
        let barrier = Arc::new(Barrier::new(writers));
        let done = Arc::new(AtomicBool::new(false));
        let reader = {
            let (dir_path, done) = (dir_path.clone(), done.clone());
            std::thread::spawn(move || {
                let mut bad = 0usize;
                while !done.load(Ordering::SeqCst) {
                    match std::fs::read(dir_path.join("store.key")) {
                        Ok(b) if b.len() != KEY_LEN => bad += 1,
                        _ => {}
                    }
                }
                bad
            })
        };
        let handles: Vec<_> = (0..writers)
            .map(|_| {
                let (dir_path, barrier) = (dir_path.clone(), barrier.clone());
                std::thread::spawn(move || {
                    let src = FileKeys::new(&dir_path);
                    let key = Key::from_slice(&[7u8; KEY_LEN]).unwrap();
                    barrier.wait();
                    (0..rounds)
                        .filter(|_| src.put("store", &key).is_err())
                        .count()
                })
            })
            .collect();
        let failed: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
        done.store(true, Ordering::SeqCst);
        let short_reads = reader.join().unwrap();
        assert_eq!(failed, 0, "puts that returned an error");
        assert_eq!(short_reads, 0, "reads that saw a file of the wrong length");
        let bytes = std::fs::read(d.join("store.key")).unwrap();
        assert!(bytes == [7u8; KEY_LEN], "the final file is not the key");
        let mode = std::fs::metadata(d.join("store.key")).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let names: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["store.key".to_string()],
            "a temporary file was left"
        );
    }

    /// Run `f` on another thread and give it `secs` seconds: a read that blocks (a FIFO with no writer) must fail the
    /// test, not hang the run. The blocked thread is left behind and ends with the process.
    fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(std::time::Duration::from_secs(secs))
            .expect("the read did not return: it blocked")
    }

    fn make_fifo(path: &Path) {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    }

    #[test]
    fn a_key_file_that_is_a_symbolic_link_is_refused_even_when_it_points_at_a_good_key() {
        let d = dir("symlink");
        let real = d.join("real");
        let k = Key::generate().unwrap();
        FileKeys::new(&real).put("store", &k).unwrap();
        let keys = d.join("keys");
        std::fs::create_dir(&keys).unwrap();
        std::os::unix::fs::symlink(real.join("store.key"), keys.join("store.key")).unwrap();
        let err = FileKeys::new(&keys).get("store").unwrap_err().to_string();
        assert!(err.contains("symbolic link"), "{err}");
        assert!(!err.contains("real"), "the link target was named: {err}");
    }

    #[test]
    fn a_dangling_symbolic_link_is_not_a_missing_key() {
        // "missing" would let a command make a new key and replace the link
        let d = dir("dangling");
        std::os::unix::fs::symlink(d.join("nowhere"), d.join("store.key")).unwrap();
        let err = FileKeys::new(&d).get("store").unwrap_err().to_string();
        assert!(err.contains("symbolic link"), "{err}");
    }

    #[test]
    fn a_fifo_in_place_of_a_key_file_is_refused_and_never_blocks() {
        let d = dir("fifo");
        make_fifo(&d.join("store.key"));
        let dir_path = d.to_path_buf();
        let err = within(10, move || FileKeys::new(&dir_path).get("store"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("not a regular file"), "{err}");
    }

    #[test]
    fn what_is_read_is_the_file_that_was_opened_even_if_the_path_is_swapped_afterwards() {
        // the window the old code had between "check the path" and "read the path": after the open, the path is
        // made a link to an attacker's key. The descriptor still reads the file that was opened.
        let d = dir("swap");
        let src = FileKeys::new(&d);
        let good = Key::generate().unwrap();
        src.put("store", &good).unwrap();
        let path = d.join("store.key");
        let file = open_secret_file(&path).unwrap();
        let evil = Key::generate().unwrap();
        FileKeys::new(&d.join("evil")).put("store", &evil).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(d.join("evil/store.key"), &path).unwrap();
        let got = read_key_file(file, &path).unwrap();
        assert!(got == good, "the swapped file was read");
        // and a new read refuses the link
        assert!(src.get("store").is_err());
    }

    #[test]
    fn the_mode_is_judged_on_the_open_descriptor_not_the_path_it_came_from() {
        let d = dir("modeswap");
        let src = FileKeys::new(&d);
        src.put("store", &Key::generate().unwrap()).unwrap();
        let path = d.join("store.key");
        let file = open_secret_file(&path).unwrap();
        // the mode changes after the open: the descriptor sees it
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        let err = read_key_file(file, &path).unwrap_err().to_string();
        assert!(
            err.contains("readable by other users") && err.contains("640"),
            "{err}"
        );
    }

    #[test]
    fn a_key_file_that_cannot_be_opened_for_another_reason_says_so() {
        let d = dir("noperm");
        let src = FileKeys::new(&d);
        src.put("store", &Key::generate().unwrap()).unwrap();
        std::fs::set_permissions(d.join("store.key"), std::fs::Permissions::from_mode(0o000))
            .unwrap();
        // root can read anything, so only a user without that power sees the refusal
        if unsafe { libc::geteuid() } != 0 {
            let err = src.get("store").unwrap_err().to_string();
            assert!(err.contains("store.key"), "{err}");
        }
    }

    #[test]
    fn a_directory_in_place_of_a_key_file_is_refused() {
        let d = dir("isdir");
        std::fs::create_dir(d.join("store.key")).unwrap();
        let err = FileKeys::new(&d).get("store").unwrap_err().to_string();
        assert!(err.contains("not a regular file"), "{err}");
    }
}

//! One bounded, non-blocking read of a small regular file, shared by the callers that must never hang on a FIFO or
//! follow a link (#2697). Each caller keeps its own cap and decides what a refusal means; nothing here prints a path.

use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Open `path` for reading without following a symlink and without blocking. `None` when it cannot be opened that way.
pub(crate) fn open_plain(path: &Path) -> Option<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .ok()
}

/// At most `cap` bytes of text from `reader`. One byte more is read, so a source that holds more than the file's size
/// said (a file that grew after the check) is still refused; more than `cap`, or not text, is `None`.
pub(crate) fn read_capped(reader: impl Read, cap: u64) -> Option<String> {
    let mut text = String::new();
    reader.take(cap + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= cap).then_some(text)
}

/// The text of an open file, only when the descriptor is a regular file of at most `cap` bytes (the opened handle is
/// checked, not the name, so a swap after a stat is caught). Oversized is refused, never truncated.
pub(crate) fn read_regular_capped(file: std::fs::File, cap: u64) -> Option<String> {
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > cap {
        return None;
    }
    read_capped(file, cap)
}

/// The text of the regular file at `path`: `open_plain` then `read_regular_capped`.
pub(crate) fn read_file_capped(path: &Path, cap: u64) -> Option<String> {
    read_regular_capped(open_plain(path)?, cap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::test_dir::TestDir;

    fn within_five_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("the read blocked (a FIFO was opened for reading)")
    }

    #[test]
    fn the_shared_read_is_bounded_regular_only_and_never_blocks() {
        let d = TestDir::new("bounded-read");
        let ok = d.join("ok");
        std::fs::write(&ok, "abc").unwrap();
        assert_eq!(read_file_capped(&ok, 10).as_deref(), Some("abc"));
        assert_eq!(read_file_capped(&ok, 3).as_deref(), Some("abc"), "exact");
        assert_eq!(read_file_capped(&ok, 2), None, "oversized is refused");

        let link = d.join("link");
        std::os::unix::fs::symlink(&ok, &link).unwrap();
        assert_eq!(read_file_capped(&link, 10), None, "symlink refused");

        let fifo = d.join("fifo");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo");
        assert_eq!(
            within_five_seconds(move || read_file_capped(&fifo, 10)),
            None
        );
        assert_eq!(read_file_capped(&d.join("missing"), 10), None);
    }
}

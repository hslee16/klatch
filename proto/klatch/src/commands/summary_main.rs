//! `klatch summary --with-main FILE` (#1414): read the one file the human named, never anything else.
//!
//! There is no default path, no environment variable and no directory scan: the path is the flag's value and nothing
//! more. The file is untrusted data: it must be a regular file, only a bounded end of it is read (`MAIN_LOG_MAX_BYTES`,
//! or `MAIN_SCAN_MAX_BYTES` when those hold no main event, #2533), and the bytes go straight to the pure parser in
//! `domain/main_log.rs`.

use super::*;
use std::io::{Read, Seek, SeekFrom};

/// The text of the main section for the file at `path`. An error (not a regular file, unreadable) is returned before
/// anything of the summary is printed.
pub(super) fn main_section(path: &str) -> Result<String> {
    let refuse = || {
        anyhow::Error::msg(format!(
            "--with-main: {} is not a readable plain file",
            klatch::domain::shown(path)
        ))
    };
    // stat before open: opening a fifo with no writer would wait forever
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(refuse());
    }
    let mut file = std::fs::File::open(path).map_err(|_| refuse())?;
    let meta = file.metadata().map_err(|_| refuse())?;
    if !meta.is_file() {
        return Err(refuse());
    }
    let len = meta.len();
    let max = klatch::domain::MAIN_LOG_MAX_BYTES as u64;
    let truncated = len > max;
    let bytes = read_end(&mut file, len, max).map_err(|_| refuse())?;
    let mut log = klatch::domain::parse_main_log(&bytes, truncated);
    if truncated && log.main.is_none() {
        let scan = klatch::domain::MAIN_SCAN_MAX_BYTES as u64;
        let window = read_end(&mut file, len, scan).map_err(|_| refuse())?;
        log.search_older(&window, len > scan);
    }
    Ok(klatch::domain::render_main(path, &log))
}

/// The last `max` bytes of the first `len` bytes of `file`, or all of them when there are fewer.
fn read_end(file: &mut std::fs::File, len: u64, max: u64) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(len.saturating_sub(max)))?;
    let mut bytes = Vec::new();
    // `take` bounds the read even when the file grows while it is read
    file.take(max).read_to_end(&mut bytes)?;
    Ok(bytes)
}

//! `klatch summary --with-main FILE` (#1414): read the one file the human named, never anything else.
//!
//! There is no default path, no environment variable and no directory scan: the path is the flag's value and nothing
//! more. The file is untrusted data: it must be a regular file, at most `MAIN_LOG_MAX_BYTES` of its end are read, and
//! the bytes go straight to the pure parser in `domain/main_log.rs`.

use super::*;
use std::io::{Read, Seek, SeekFrom};

/// The text of the main section for the file at `path`. An error (not a regular file, unreadable) is returned before
/// anything of the summary is printed.
pub(super) fn main_section(path: &str) -> Result<String> {
    let refuse = |why: &str| {
        anyhow::Error::msg(format!(
            "--with-main: {} is {why}",
            klatch::domain::shown(path)
        ))
    };
    // stat before open: opening a fifo with no writer would wait forever
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(refuse("not a readable plain file"));
    }
    let mut file = std::fs::File::open(path).map_err(|_| refuse("not readable"))?;
    let len = file.metadata().map_err(|_| refuse("not readable"))?;
    if !len.is_file() {
        return Err(refuse("not a plain file"));
    }
    let max = klatch::domain::MAIN_LOG_MAX_BYTES as u64;
    let truncated = len.len() > max;
    if truncated {
        file.seek(SeekFrom::Start(len.len() - max))
            .map_err(|_| refuse("not readable"))?;
    }
    let mut bytes = Vec::new();
    // `take` bounds the read even when the file grows while it is read
    file.take(max)
        .read_to_end(&mut bytes)
        .map_err(|_| refuse("not readable"))?;
    let log = klatch::domain::parse_main_log(&bytes, truncated);
    Ok(klatch::domain::render_main(path, &log))
}

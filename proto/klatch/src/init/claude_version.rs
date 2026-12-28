//! The Claude Code version the inbox wake needs (#3168): `klatch init --wake-inbox` says so, and when a `claude` is on
//! `PATH` it asks it for its version and stops before writing anything if that is older. No `claude` on `PATH`, or an
//! answer that is not a version, is not an error: the requirement is said and the install goes on.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The first Claude Code version with the session inbox socket the inbox wake writes to.
pub(super) const WAKE_INBOX_MIN: (u32, u32, u32) = (2, 1, 224);

/// The sentence every mention of the requirement uses.
pub(super) const WAKE_INBOX_NEEDS: &str = "the inbox wake needs Claude Code 2.1.224 or later";

const ASK_FOR: Duration = Duration::from_secs(5);

/// `x.y.z` from the start of `claude --version` output (`2.1.224 (Claude Code)`).
pub(super) fn parse(text: &str) -> Option<(u32, u32, u32)> {
    let word = text.split_whitespace().next()?;
    let mut parts = word.split('.');
    let v = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(v)
}

/// What `program --version` says, if the program is there and succeeds in time. The caller names the program, so that the
/// program-start guard sees each name where it is written.
pub(crate) fn asked(mut program: Command) -> Option<String> {
    let mut child = program
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) if status.success() => break,
            Some(_) => return None,
            None if started.elapsed() > ASK_FOR => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut text).ok()?;
    Some(text.trim().to_string())
}

/// Err with the reason when the `claude` on `PATH` is older than the inbox wake needs.
pub(super) fn check() -> Result<(), String> {
    let Some(text) = asked(Command::new("claude")) else {
        return Ok(());
    };
    match parse(&text) {
        Some(v) if v < WAKE_INBOX_MIN => Err(format!(
            "{WAKE_INBOX_NEEDS}, and the claude on PATH is {}.{}.{}; update Claude Code, or leave --wake-inbox out",
            v.0, v.1, v.2
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_from_the_start_of_the_answer() {
        assert_eq!(parse("2.1.224 (Claude Code)"), Some((2, 1, 224)));
        assert_eq!(parse("2.1.9"), Some((2, 1, 9)));
        assert_eq!(parse("claude 2.1.224"), None);
        assert_eq!(parse("2.1"), None);
        assert_eq!(parse("2.1.224.1"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn versions_compare_as_numbers_not_text() {
        assert!((2, 1, 99) < WAKE_INBOX_MIN);
        assert!((2, 1, 224) >= WAKE_INBOX_MIN);
        assert!((2, 2, 0) >= WAKE_INBOX_MIN);
        assert!((10, 0, 0) >= WAKE_INBOX_MIN);
    }
}

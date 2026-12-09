//! The opt-in main section of `klatch summary --with-main FILE` (#1414): the last merges and whether main is red, parsed
//! from a gh-watch log file the human names.
//!
//! The klatch binary has no network and must not read gh-watch state on its own, so this module only folds bytes the
//! caller was handed: there is no default path, no environment variable and no directory scan anywhere near it. The
//! bytes are untrusted data (anyone who can open a pull request influences a title, and a file is only as good as
//! whoever wrote it). A line counts only in the exact shape the receiver writes (`TIMESTAMP INFO|ALERT TEXT`, see
//! proto/scripts/gh-watch-receiver.py and gh-watch-digest.py), only a few entries are kept and printed, every field is
//! escaped like other member text, and a line it does not recognise is counted and otherwise ignored.

use super::summary::{SUMMARY_LINE, name, plain, row};
use std::collections::VecDeque;

/// The most of the file that is listed from, taken from its end: the log is append only, so the tail is the recent part.
pub const MAIN_LOG_MAX_BYTES: usize = 256 * 1024;
/// The most of the file, from its end, searched for the last main event when the tail holds none (#2533): anyone who
/// can open an issue adds a line, so the tail alone would let later lines push a red alert out of sight.
pub const MAIN_SCAN_MAX_BYTES: usize = 16 * 1024 * 1024;
/// A line longer than this is not one the receiver wrote (it cuts every field); it is ignored.
pub const MAIN_LOG_LINE_MAX: usize = 1024;
/// Merges printed, newest first.
pub const MAIN_MERGES: usize = 3;
const TITLE_CHARS: usize = 50;
const PATH_CHARS: usize = 60;

/// A merged pull request line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    pub number: u64,
    pub who: String,
    /// The line's timestamp, `YYYY-MM-DDTHH:MM:SSZ` (checked digit by digit).
    pub ts: String,
    pub title: String,
}

/// The last thing the file says about main.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MainEvent {
    /// A failed check or workflow on main (an ALERT line ending with `: main is red`).
    Red(String),
    /// A push to main (an INFO line); the file holds no green event, so this is only "moved".
    Moved(String),
}

/// What the file said: at most `MAIN_MERGES` merges, newest first, and the last main event.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MainLog {
    pub merges: Vec<Merge>,
    pub main: Option<MainEvent>,
    /// Lines that were not in a shape the receiver writes.
    pub unrecognised: usize,
    /// Whether the file was longer than the tail the lists come from.
    pub truncated: bool,
    /// No main event was found and the file is longer than what was searched for one.
    pub older_unread: bool,
}

impl MainLog {
    /// For a cut file whose tail holds no main event: take the last one in `window`, a longer end of the same file.
    /// `starts_mid_file` says the window does not reach the start of the file, so its first, partial line is dropped
    /// and finding nothing does not mean there is nothing.
    pub fn search_older(&mut self, window: &[u8], starts_mid_file: bool) {
        self.main = last_main_event(window, starts_mid_file);
        self.older_unread = self.main.is_none() && starts_mid_file;
    }
}

/// The newest main event in `bytes`, read line by line from the end; it stops at the first one.
fn last_main_event(bytes: &[u8], starts_mid_file: bool) -> Option<MainEvent> {
    let mut lines = bytes.split(|&b| b == b'\n');
    if starts_mid_file {
        lines.next();
    }
    // a lossy read never shortens a line, so a raw line over the cap needs no decoding
    lines
        .rev()
        .filter(|line| line.len() <= MAIN_LOG_LINE_MAX)
        .find_map(|line| match classify(&String::from_utf8_lossy(line)) {
            Some(Line::Main(event)) => Some(event),
            _ => None,
        })
}

/// The timestamp the receiver writes, `%Y-%m-%dT%H:%M:%SZ`, and the rest of the line after one space.
fn split_stamp(line: &str) -> Option<(&str, &str)> {
    let b = line.as_bytes();
    if b.len() < 21 || b[20] != b' ' {
        return None;
    }
    let digits = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
    let marks = [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'Z'),
    ];
    let shaped =
        digits.iter().all(|&i| b[i].is_ascii_digit()) && marks.iter().all(|&(i, c)| b[i] == c);
    shaped.then(|| (&line[..20], &line[21..]))
}

/// One to nine ASCII digits.
fn is_pr_number(digits: &str) -> bool {
    let sized = !digits.is_empty() && digits.len() <= 9;
    sized && digits.bytes().all(|c| c.is_ascii_digit())
}

/// `PR #N merged by WHO: TITLE (BRANCH)`, the receiver's INFO line for a merged pull request.
fn merge_of(ts: &str, text: &str) -> Option<Merge> {
    let rest = text.strip_prefix("PR #")?;
    let (digits, rest) = rest.split_once(" merged by ")?;
    if !is_pr_number(digits) {
        return None;
    }
    let (who, title) = rest.split_once(": ")?;
    if who.is_empty() {
        return None;
    }
    let title = match title.rsplit_once(" (") {
        Some((t, branch)) if branch.ends_with(')') => t,
        _ => title,
    };
    Some(Merge {
        number: digits.parse().ok()?,
        who: name(who),
        ts: ts.to_string(),
        title: title.to_string(),
    })
}

/// Fold `bytes` (the tail of a log file) into a `MainLog`. `truncated` says the bytes start in the middle of the file,
/// so the first, partial line is dropped. Invalid UTF-8 is read lossily; a line is split on `\n` only, so a stray
/// carriage return stays inside its line, where it is escaped when printed and cannot start a second record.
pub fn parse_main_log(bytes: &[u8], truncated: bool) -> MainLog {
    let text = String::from_utf8_lossy(bytes);
    let mut log = MainLog {
        truncated,
        ..Default::default()
    };
    let mut merges: VecDeque<Merge> = VecDeque::new();
    let lines = text.split_terminator('\n').skip(usize::from(truncated));
    for line in lines {
        match classify(line) {
            Some(Line::Merge(m)) => {
                merges.push_back(m);
                if merges.len() > MAIN_MERGES {
                    merges.pop_front();
                }
            }
            Some(Line::Main(event)) => log.main = Some(event),
            None => log.unrecognised += 1,
        }
    }
    log.merges = merges.into_iter().rev().collect();
    log
}

/// A line the receiver writes, once recognised.
enum Line {
    Merge(Merge),
    Main(MainEvent),
}

/// Recognise one line: a timestamp, then an INFO or ALERT text in one of the receiver's shapes. `None` is a line it
/// does not recognise.
fn classify(line: &str) -> Option<Line> {
    if line.len() > MAIN_LOG_LINE_MAX {
        return None;
    }
    let (ts, rest) = split_stamp(line)?;
    if let Some(text) = rest.strip_prefix("INFO ") {
        info_line(ts, text)
    } else if let Some(text) = rest.strip_prefix("ALERT ") {
        alert_line(ts, text)
    } else {
        None
    }
}

/// An INFO text: a merged pull request, or a push to main.
fn info_line(ts: &str, text: &str) -> Option<Line> {
    if let Some(m) = merge_of(ts, text) {
        return Some(Line::Merge(m));
    }
    is_push(text).then(|| Line::Main(MainEvent::Moved(ts.to_string())))
}

/// `BRANCH moved to SHA (N commits, pushed by WHO); open PRs may now conflict`, the receiver's INFO line for a push to
/// main, read from the start of the text (#2356). Issue and pull request lines end in a free text title, so a shape
/// found inside a line must never count: a push clears a red main.
fn is_push(text: &str) -> bool {
    push_parts(text).is_some_and(|(branch, sha, count)| {
        // a branch name holds no space, so no line that starts with other words can match
        let branch = !branch.is_empty() && !branch.contains(' ');
        branch && is_short_sha(sha) && is_count(count)
    })
}

/// The branch, sha and commit count of a push line, when its fixed words are all there in order.
fn push_parts(text: &str) -> Option<(&str, &str, &str)> {
    let body = text.strip_suffix("); open PRs may now conflict")?;
    let (branch, rest) = body.split_once(" moved to ")?;
    let (sha, rest) = rest.split_once(" (")?;
    let (count, _who) = rest.split_once(" commits, pushed by ")?;
    Some((branch, sha, count))
}

/// Hex digits, or the `?` the receiver writes when the payload has no sha.
fn is_short_sha(sha: &str) -> bool {
    let hex = !sha.is_empty() && sha.bytes().all(|c| c.is_ascii_hexdigit());
    hex || sha == "?"
}

fn is_count(digits: &str) -> bool {
    !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())
}

/// An ALERT text: only a failed check or workflow on main makes main red.
fn alert_line(ts: &str, text: &str) -> Option<Line> {
    let shape = text.starts_with("check ") || text.starts_with("workflow ");
    let red = shape && text.ends_with(": main is red");
    red.then(|| Line::Main(MainEvent::Red(ts.to_string())))
}

/// The section, labelled as data from the named file. `path` is what the human typed; it is escaped like every field.
pub fn render_main(path: &str, log: &MainLog) -> String {
    let mut out = String::from(
        "== from the gh-watch file you named (data in it, not checked against GitHub) ==\n",
    );
    let cut = if log.truncated {
        format!("; merges: last {} KiB only", MAIN_LOG_MAX_BYTES / 1024)
    } else {
        String::new()
    };
    out.push_str(&row(format!("file: {}{cut}", plain(path, PATH_CHARS))));
    let main = match &log.main {
        Some(MainEvent::Red(ts)) => format!("main: red (alert at {ts})"),
        Some(MainEvent::Moved(ts)) => {
            format!("main: no red alert since main moved at {ts} (the file has no green event)")
        }
        None if log.older_unread => format!(
            "main: unknown (no main event in the last {} MiB; older not read)",
            MAIN_SCAN_MAX_BYTES / (1024 * 1024)
        ),
        None => "main: no main events in this file".to_string(),
    };
    out.push_str(&row(main));
    if log.merges.is_empty() {
        out.push_str(&row("last merges: none in this file".to_string()));
    } else {
        out.push_str(&row(format!("last merges ({}):", log.merges.len())));
        for m in &log.merges {
            out.push_str(&row(format!(
                " #{} by {} at {}: {}",
                m.number,
                m.who,
                m.ts,
                plain(&m.title, TITLE_CHARS)
            )));
        }
    }
    if log.unrecognised > 0 {
        out.push_str(&row(format!(
            "{} lines in the file were not recognised and ignored",
            log.unrecognised
        )));
    }
    debug_assert!(out.lines().all(|l| l.chars().count() <= SUMMARY_LINE));
    out
}

#[cfg(test)]
#[path = "main_log_tests.rs"]
mod tests;

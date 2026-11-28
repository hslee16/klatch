//! An operator-supplied path as it may appear in an error or a log line (#1796).
//!
//! `Path::display` writes control, bidi and invisible characters as they are, so a path from a flag (`--socket`,
//! `--tls-cert`, ...) could set a terminal title, clear the screen or reorder the text that follows it. Every print of
//! such a path goes through [`shown_path`]; the echo tests in `shown_path_tests.rs` drive the real message builders.

use std::path::Path;

/// `path` as plain ASCII: lossy UTF-8, then [`klatch::domain::shown`] (every character that is not printable ASCII, and
/// the backslash, becomes a `\u{..}` escape; a very long path is cut). A plain path comes back unchanged.
pub fn shown_path(path: &Path) -> String {
    klatch::domain::shown(path.to_string_lossy())
}

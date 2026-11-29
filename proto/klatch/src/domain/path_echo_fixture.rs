//! Shared by the path echo tests (#1805): a hostile path part and the checks every message about a path must pass. The
//! library and the binary both compile this file into their tests, as `store/test_dir.rs` is.

use std::path::{Path, PathBuf};

/// An escape sequence that sets the terminal title, a bidi override and a zero width character, in one name.
pub(crate) const NASTY: &str = "no\u{1b}]0;PWN\u{7}\u{202e}dir\u{200b}s";

/// The escaped form of [`NASTY`], as `shown` writes it.
pub(crate) const ESCAPED: &str = "no\\u{1b}]0;PWN\\u{7}\\u{202e}dir\\u{200b}s";

/// A directory of a throwaway home under `/tmp` (a short prefix: `shown` cuts a path at 128 bytes, and the hostile part
/// must stay inside that), removed on drop.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(tag: &str) -> Scratch {
        let dir = PathBuf::from("/tmp").join(format!("k5-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// The hostile directory inside this scratch directory (created).
    pub(crate) fn nasty(&self) -> PathBuf {
        let dir = self.0.join(NASTY);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A hostile path that does not exist.
pub(crate) fn nasty_gone() -> PathBuf {
    PathBuf::from("/nonexistent-klatch-1805").join(NASTY)
}

/// `text` has no raw control, bidi or zero width character, and holds the escaped form.
pub(crate) fn clean(text: &str) {
    no_raw(text);
    assert!(
        text.contains(ESCAPED),
        "the escaped form is missing: {text}"
    );
}

/// `text` has no control character (a line break is fine), no bidi override and no zero width character.
pub(crate) fn no_raw(text: &str) {
    assert!(
        !text.chars().any(|c| c.is_control() && c != '\n'),
        "a control character is printed: {text:?}"
    );
    assert!(
        !text.contains('\u{202e}') && !text.contains('\u{200b}'),
        "a bidi or zero width character is printed: {text:?}"
    );
}

pub(crate) fn err(r: anyhow::Result<impl Sized>) -> String {
    format!("{:#}", r.err().expect("an error"))
}

/// A path under `dir` that is hostile (not created).
pub(crate) fn nasty_in(dir: &Path) -> PathBuf {
    dir.join(NASTY)
}

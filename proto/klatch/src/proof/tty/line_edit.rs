//! The line editing a macOS terminal does in canonical mode, done here for a hidden prompt (#2593).
//!
//! macOS keeps at most 1024 bytes of a line in canonical mode, newline included: once a line is full the newline,
//! Ctrl-C and Ctrl-D are dropped and the read never returns. So a hidden prompt there reads the keys as they come and
//! applies the editing keys of the terminal's own settings itself. `line_edit/tests.rs` compares it with the kernel,
//! sequence by sequence. Nothing here writes to the terminal.

use zeroize::Zeroizing;

/// The most held of one line while it is typed, its end included (what Linux holds). Keys past it are dropped, but the
/// line can still be ended and edited.
const HELD: usize = 4096;

/// One line being typed. The buffer is allocated once, so it never leaves a copy behind, and is wiped on drop.
pub(super) struct LineEdit {
    /// The settings the person had, which say what the keys are.
    settings: libc::termios,
    held: Zeroizing<Vec<u8>>,
    /// Which places of `held` hold a key taken literally: word erase does not see a blank there.
    as_it_is: Vec<bool>,
    /// The last key was the "take the next one as it is" key (Ctrl-V).
    literal: bool,
    /// `held` was handed out and starts again with the next key.
    handed_out: bool,
}

/// The settings that make the terminal hand over each key as it is typed, from the settings of a hidden prompt.
pub(super) fn key_by_key(quiet: &mut libc::termios) {
    quiet.c_lflag &= !(libc::ICANON | libc::IEXTEN);
    // carriage return and newline are translated here, so that a key taken literally is not
    quiet.c_iflag &= !(libc::ICRNL | libc::INLCR | libc::IGNCR);
    quiet.c_cc[libc::VMIN] = 1;
    quiet.c_cc[libc::VTIME] = 0;
}

impl LineEdit {
    pub(super) fn new(settings: libc::termios) -> Self {
        Self {
            settings,
            held: Zeroizing::new(Vec::with_capacity(HELD)),
            as_it_is: vec![false; HELD],
            literal: false,
            handed_out: false,
        }
    }

    /// What has been typed so far (nothing once a line was handed out).
    pub(super) fn typed(&self) -> &[u8] {
        if self.handed_out { &[] } else { &self.held }
    }

    /// Whether `byte` is the key at `index` of the terminal's settings, and that key is not switched off.
    fn is(&self, byte: u8, index: usize) -> bool {
        let key = self.settings.c_cc[index];
        key != libc::_POSIX_VDISABLE && byte == key
    }

    /// Take one key. `Some` is what a canonical read would return now: a line with its end, the part typed before an
    /// end-of-input key, or nothing at all (end of input on an empty line).
    pub(super) fn press(&mut self, byte: u8) -> Option<&[u8]> {
        if std::mem::take(&mut self.handed_out) {
            self.held.clear();
        }
        if std::mem::take(&mut self.literal) {
            self.hold(byte, true);
            return None;
        }
        let extended = self.settings.c_lflag & libc::IEXTEN != 0;
        if extended && self.is(byte, libc::VLNEXT) {
            self.literal = true;
            return None;
        }
        if extended && self.is(byte, libc::VDISCARD) {
            return None;
        }
        let byte = self.translate(byte)?;
        if self.edit(byte, extended) {
            return None;
        }
        let ends_input = self.is(byte, libc::VEOF);
        if !ends_input {
            let ends_line =
                byte == b'\n' || self.is(byte, libc::VEOL) || self.is(byte, libc::VEOL2);
            if !ends_line {
                self.hold(byte, false);
                return None;
            }
            self.held.push(byte);
        }
        self.handed_out = true;
        Some(&self.held)
    }

    fn hold(&mut self, byte: u8, as_it_is: bool) {
        // one place is kept for the end of the line, so the buffer never grows
        if self.held.len() < HELD - 1 {
            self.as_it_is[self.held.len()] = as_it_is;
            self.held.push(byte);
        }
    }

    /// The input translations of carriage return and newline; `None` when the key is ignored.
    fn translate(&self, byte: u8) -> Option<u8> {
        let flags = self.settings.c_iflag;
        match byte {
            b'\r' if flags & libc::IGNCR != 0 => None,
            b'\r' if flags & libc::ICRNL != 0 => Some(b'\n'),
            b'\n' if flags & libc::INLCR != 0 => Some(b'\r'),
            other => Some(other),
        }
    }

    /// Apply an editing key; whether `byte` was one.
    fn edit(&mut self, byte: u8, extended: bool) -> bool {
        if self.is(byte, libc::VERASE) {
            self.erase_character();
        } else if self.is(byte, libc::VKILL) {
            self.held.clear();
        } else if extended && self.is(byte, libc::VWERASE) {
            self.erase_word();
        } else {
            // keys that only redraw or report: the kernel keeps them out of the line
            return extended && (self.is(byte, libc::VREPRINT) || self.is(byte, libc::VSTATUS));
        }
        true
    }

    /// Erase the last character: the last byte, or with `IUTF8` every byte of the last UTF-8 sequence.
    fn erase_character(&mut self) {
        let utf8 = self.settings.c_iflag & libc::IUTF8 != 0;
        while let Some(byte) = self.held.pop() {
            if !utf8 || byte & 0xc0 != 0x80 {
                return;
            }
        }
    }

    /// Erase the blanks at the end and the word before them. With `ALTWERASE` a word also stops where letters, digits
    /// `_` and bytes outside ASCII meet anything else.
    fn erase_word(&mut self) {
        let letter = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || !b.is_ascii();
        while self.ends_in_a_blank() {
            self.held.pop();
        }
        if self.held.pop().is_none() {
            return;
        }
        let Some(&first) = self.held.last() else {
            return;
        };
        let kind = (self.settings.c_lflag & libc::ALTWERASE != 0).then(|| letter(first));
        while !self.ends_in_a_blank()
            && self
                .held
                .last()
                .is_some_and(|&b| kind.is_none_or(|k| letter(b) == k))
        {
            self.held.pop();
        }
    }

    fn ends_in_a_blank(&self) -> bool {
        matches!(self.held.last(), Some(b' ' | b'\t')) && !self.as_it_is[self.held.len() - 1]
    }
}

pub(super) mod echo;

#[cfg(test)]
mod tests;

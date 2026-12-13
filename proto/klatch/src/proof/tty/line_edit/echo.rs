//! The echoed prompt on macOS (#2599): the keys are edited by `LineEdit`, so a long typed answer still ends on Enter,
//! and the text is drawn here, so what the terminal shows is never a raw byte the person did not type.
//!
//! The terminal does not echo in this mode. Each key changes the typed text only by appending to it or by cutting it
//! short, so the drawing is the backspaces for the cut part and the new part. Control bytes are shown as `^X` and
//! bytes that are not text as `?`, so typed or injected escape sequences are never sent back to the terminal.

use super::LineEdit;
use crate::proof::ProofError;
use crate::proof::tty::Entry;

/// The most columns of the typed line that are drawn (#2708). Erasing is a backspace, a space and a backspace per
/// character, which only works on one row and for one-column characters, so the drawing stays well inside a row and
/// shows only what is one column wide. No accepted answer is near this length; the rest is still read, just not shown.
pub(super) const SHOWN_MAX: usize = 40;

/// What the terminal shows for the typed bytes: text as it is, controls as `^X`, anything else as `?`, at most
/// `SHOWN_MAX` characters. The end of a UTF-8 character that is not complete yet shows nothing.
pub(super) fn rendered(bytes: &[u8]) -> String {
    rendered_all(bytes).chars().take(SHOWN_MAX).collect()
}

fn rendered_all(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                push_text(&mut out, text);
                return out;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                push_text(&mut out, std::str::from_utf8(good).unwrap_or_default());
                match e.error_len() {
                    None => return out,
                    Some(n) => {
                        out.push('?');
                        rest = &bad[n..];
                    }
                }
            }
        }
    }
}

fn push_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\u{7f}' => out.push_str("^?"),
            c if (c as u32) < 0x20 => {
                out.push('^');
                out.push(((c as u8) ^ 0x40) as char);
            }
            c if c.is_control() => out.push('?'),
            // printable ASCII and Latin letters are one column; anything else may be double width or zero width
            c if c.is_ascii() || ('\u{a0}'..='\u{24f}').contains(&c) => out.push(c),
            _ => out.push('?'),
        }
    }
}

/// The bytes to send so the screen goes from `before` to `after`: a backspace, a space and a backspace for each
/// character cut from the end, then the characters added.
pub(super) fn redraw(before: &str, after: &str) -> String {
    let same = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = String::new();
    for _ in same..before.chars().count() {
        out.push_str("\u{8} \u{8}");
    }
    out.extend(after.chars().skip(same));
    out
}

/// Read one echoed line key by key. `next` gives one byte (`None` is end of input) and `draw` shows text on the
/// terminal. Ctrl-C ends the read as an abort at once, as a hidden prompt does.
pub(in crate::proof::tty) fn read_echoed(
    settings: libc::termios,
    mut next: impl FnMut() -> Option<u8>,
    mut draw: impl FnMut(&str),
    entry: &mut Entry,
) -> Result<(), ProofError> {
    let mut edit = LineEdit::new(settings);
    let mut on_screen = String::new();
    loop {
        let Some(key) = next() else {
            return Err(ProofError::Aborted);
        };
        if key == 3 {
            return Err(ProofError::Aborted);
        }
        match edit.press(key) {
            Some(read) => {
                if let Some(done) = entry.take(read) {
                    return done;
                }
                // end-of-input key with text typed: the text went to the reader and stays on the screen
                on_screen.clear();
            }
            None => {
                let now = rendered(edit.typed());
                let change = redraw(&on_screen, &now);
                if !change.is_empty() {
                    draw(&change);
                }
                on_screen = now;
            }
        }
    }
}

#[cfg(test)]
mod tests;

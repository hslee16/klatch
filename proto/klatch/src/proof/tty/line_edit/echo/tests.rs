//! The echoed line without a terminal: bytes from a slice, drawing into a string (#2599).
use super::*;

#[cfg(test)]
fn settings() -> libc::termios {
    // SAFETY: termios is plain data; all zero is a valid value.
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    t.c_iflag = libc::ICRNL;
    t.c_cc[libc::VERASE] = 0x7f;
    t.c_cc[libc::VKILL] = 0x15;
    t.c_cc[libc::VEOF] = 4;
    t
}

fn run(keys: &[u8]) -> (Result<(), ProofError>, Entry, String) {
    let mut entry = Entry::new(true);
    let mut it = keys.iter().copied();
    let mut screen = String::new();
    let r = read_echoed(settings(), || it.next(), |t| screen.push_str(t), &mut entry);
    (r, entry, screen)
}

#[test]
fn a_line_over_the_terminal_cap_still_ends_on_enter() {
    let mut keys = vec![b'a'; 2000];
    keys.push(b'\r');
    let (r, entry, _) = run(&keys);
    assert!(r.is_ok());
    assert!(entry.overflow, "a line past the limit is refused, not kept");
}

#[test]
fn a_short_line_is_returned_whole() {
    let (r, entry, screen) = run(b"yes\r");
    assert!(r.is_ok());
    assert_eq!(entry.line.as_slice(), b"yes");
    assert_eq!(screen, "yes");
}

#[test]
fn erase_goes_back_on_the_screen_and_in_the_line() {
    let (r, entry, screen) = run(b"yex\x7fs\r");
    assert!(r.is_ok());
    assert_eq!(entry.line.as_slice(), b"yes");
    assert_eq!(screen, "yex\u{8} \u{8}s");
}

#[test]
fn escapes_are_never_sent_back() {
    let (r, _, screen) = run(b"a\x1b[31m\x9bz\r");
    assert!(r.is_ok());
    assert!(!screen.contains('\x1b'), "{screen:?}");
    assert!(
        screen.bytes().all(|b| (0x20..0x7f).contains(&b)),
        "{screen:?}"
    );
}

#[test]
fn ctrl_c_aborts_and_end_of_input_aborts() {
    assert!(matches!(run(b"ab\x03").0, Err(ProofError::Aborted)));
    assert!(matches!(run(b"ab").0, Err(ProofError::Aborted)));
    assert!(matches!(run(b"\x04").0, Err(ProofError::Aborted)));
}

#[test]
fn rendered_marks_controls_and_bad_bytes() {
    assert_eq!(rendered(b"a\x01\x7f"), "a^A^?");
    assert_eq!(rendered(&[0xff, b'b']), "?b");
    assert_eq!(rendered("é".as_bytes()), "é");
    assert_eq!(rendered(&[0xc3]), "");
    assert_eq!(rendered(&[0xc2, 0x9b]), "?");
}

#[test]
fn redraw_cuts_then_adds() {
    assert_eq!(redraw("abc", "abcd"), "d");
    assert_eq!(redraw("abc", "ab"), "\u{8} \u{8}");
    assert_eq!(redraw("abc", "x"), "\u{8} \u{8}\u{8} \u{8}\u{8} \u{8}x");
}

#[test]
fn the_shown_text_never_wraps_a_row() {
    let mut keys = vec![b'a'; 200];
    keys.push(b'\r');
    let (_, _, screen) = run(&keys);
    assert_eq!(screen.chars().count(), SHOWN_MAX);
    let long = rendered(&[b'^'; 200]);
    assert_eq!(long.chars().count(), SHOWN_MAX);
}

#[test]
fn erasing_a_capped_line_does_not_back_up_over_text_never_shown() {
    let mut keys = vec![b'a'; 100];
    keys.extend_from_slice(b"\x7f\x7f");
    let (_, _, screen) = run(&keys);
    assert!(!screen.contains('\u{8}'), "{screen:?}");
}

#[test]
fn characters_that_may_be_double_width_show_as_a_mark() {
    assert_eq!(rendered("a\u{4e2d}\u{1f600}b".as_bytes()), "a??b");
    assert_eq!(rendered("\u{e9}\u{301}".as_bytes()), "\u{e9}?");
}

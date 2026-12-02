//! Which terminal an admin proof is attempted from (#1274): a short label that is not secret, the controlling
//! terminal's device and its session. The human's terminal gives the same label for every command typed in it; a
//! program that makes a pseudo-terminal of its own gets a different one, so its wrong guesses are counted apart.

/// Keep a label to plain characters and a short length, so it can sit in a policy row and an audit row.
pub(super) fn clean(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/') {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if s.is_empty() { "none".into() } else { s }
}

/// The label of this process's controlling terminal: `tty/s<session id>` (`tty/s4121`), or `none` when
/// the process has no terminal (it cannot be asked anyway, so nothing is charged to it).
pub fn current() -> String {
    clean(&super::tty::terminal_label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_plain_and_short() {
        assert_eq!(clean("tty/s4121"), "tty/s4121");
        assert_eq!(clean("a;b=c d"), "a_b_c_d");
        assert_eq!(clean(""), "none");
        assert_eq!(clean(&"x".repeat(200)).len(), 48);
    }

    use crate::proof::tty::label_with;

    /// #2050: the label never depends on a device name lookup, so one terminal has one label however it is reached.
    #[test]
    fn one_terminal_has_one_label_by_every_route() {
        let by_fd = |n: i32| move |fd: i32| fd == n;
        let none = |_: i32| false;
        let sid = 4121;
        let via_stdin = label_with(sid, by_fd(0), || false);
        let via_stdout = label_with(sid, by_fd(1), || false);
        let via_stderr = label_with(sid, by_fd(2), || false);
        let via_dev_tty = label_with(sid, none, || true);
        assert_eq!(via_stdin, "tty/s4121");
        for other in [&via_stdout, &via_stderr, &via_dev_tty] {
            assert_eq!(*other, via_stdin);
        }
        // never an empty device
        assert!(!via_stdin.starts_with('/'));
    }

    #[test]
    fn no_terminal_is_none_and_a_failed_session_lookup_is_one_fixed_label() {
        assert_eq!(label_with(4121, |_| false, || false), "none");
        // getsid failing (-1) charges one fixed label for every such caller, never a label of its own
        let a = label_with(-1, |fd| fd == 0, || false);
        let b = label_with(-1, |_| false, || true);
        assert_eq!(a, b);
        assert_eq!(a, "tty/s-1");
    }
}

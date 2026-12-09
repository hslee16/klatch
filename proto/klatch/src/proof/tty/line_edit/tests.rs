//! The editing here against the kernel's own canonical mode, on a pseudo-terminal of the test's own (#2593).
use super::*;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

struct Pty {
    master: OwnedFd,
    slave: OwnedFd,
}

impl Pty {
    fn new() -> Self {
        let (mut m, mut s) = (0, 0);
        // SAFETY: openpty fills two descriptors; no termios or winsize is passed.
        let r = unsafe {
            libc::openpty(
                &mut m,
                &mut s,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(r, 0, "openpty: {}", std::io::Error::last_os_error());
        // SAFETY: both are fresh descriptors we own; the slave must not block a read that has nothing to give.
        unsafe {
            libc::fcntl(s, libc::F_SETFL, libc::O_NONBLOCK);
            Self {
                master: OwnedFd::from_raw_fd(m),
                slave: OwnedFd::from_raw_fd(s),
            }
        }
    }

    fn settings(&self) -> libc::termios {
        // SAFETY: termios is plain data; tcgetattr fills it.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        assert_eq!(
            unsafe { libc::tcgetattr(self.slave.as_raw_fd(), &mut t) },
            0
        );
        t
    }

    /// Set the terminal as a hidden prompt does (`more` last), then type `keys`.
    fn type_hidden(&self, settings: &libc::termios, more: fn(&mut libc::termios), keys: &[u8]) {
        let mut quiet = *settings;
        quiet.c_lflag &= !(libc::ECHO | libc::ISIG);
        quiet.c_lflag |= libc::ICANON;
        more(&mut quiet);
        // SAFETY: sets the settings of our own pseudo-terminal, dropping what the last sequence left. `TCSANOW`, as the
        // other two wait for output (a bell, a redraw) that nothing here has read.
        unsafe {
            libc::tcflush(self.slave.as_raw_fd(), libc::TCIOFLUSH);
            assert_eq!(
                libc::tcsetattr(self.slave.as_raw_fd(), libc::TCSANOW, &quiet),
                0
            );
            let n = libc::write(self.master.as_raw_fd(), keys.as_ptr().cast(), keys.len());
            assert_eq!(n, keys.len() as isize);
        }
    }

    /// What each read of the slave returns until it has nothing more.
    fn reads(&self, at_most: usize) -> Vec<Vec<u8>> {
        let mut reads = Vec::new();
        loop {
            let mut buf = [0u8; 2048];
            // SAFETY: reads into a live buffer of at least that length.
            let n = unsafe { libc::read(self.slave.as_raw_fd(), buf.as_mut_ptr().cast(), at_most) };
            // a terminal read key by key gives nothing (0) only when it has nothing, a canonical one at end of input
            if n < 0 || (n == 0 && at_most == 1) {
                return reads;
            }
            reads.push(buf[..n as usize].to_vec());
        }
    }

    /// What canonical reads return when `keys` are typed under `settings`.
    fn canonical(&self, settings: &libc::termios, keys: &[u8]) -> Vec<Vec<u8>> {
        self.type_hidden(settings, |_| {}, keys);
        self.reads(2048)
    }

    /// What the editing here makes of the same keys, read from a terminal set to hand them over one by one.
    fn edited(&self, settings: &libc::termios, keys: &[u8]) -> Vec<Vec<u8>> {
        self.type_hidden(settings, key_by_key, keys);
        let mut edit = LineEdit::new(*settings);
        self.reads(1)
            .iter()
            .filter_map(|key| edit.press(key[0]).map(<[u8]>::to_vec))
            .collect()
    }
}

/// The settings a new terminal has, and others a person might have.
fn variants(base: libc::termios) -> Vec<(&'static str, libc::termios)> {
    let with = |change: &dyn Fn(&mut libc::termios)| {
        let mut t = base;
        change(&mut t);
        t
    };
    vec![
        ("as opened", base),
        ("utf8", with(&|t| t.c_iflag |= libc::IUTF8)),
        ("no utf8", with(&|t| t.c_iflag &= !libc::IUTF8)),
        ("no iexten", with(&|t| t.c_lflag &= !libc::IEXTEN)),
        (
            "utf8 and alternate word erase",
            with(&|t| {
                t.c_iflag |= libc::IUTF8;
                t.c_lflag |= libc::ALTWERASE;
            }),
        ),
        (
            "alternate word erase",
            with(&|t| t.c_lflag |= libc::ALTWERASE),
        ),
        ("no cr to nl", with(&|t| t.c_iflag &= !libc::ICRNL)),
        ("cr ignored", with(&|t| t.c_iflag |= libc::IGNCR)),
        ("nl to cr", with(&|t| t.c_iflag |= libc::INLCR)),
        (
            "end of line keys",
            with(&|t| {
                t.c_cc[libc::VEOL] = b';';
                t.c_cc[libc::VEOL2] = b',';
            }),
        ),
        (
            "erase is ctrl-h, kill is off",
            with(&|t| {
                t.c_cc[libc::VERASE] = 8;
                t.c_cc[libc::VKILL] = libc::_POSIX_VDISABLE;
            }),
        ),
    ]
}

/// Ordinary characters, UTF-8 pieces, every editing key and the keys the prompt itself looks at. Left out: XON and XOFF
/// (the kernel keeps handling flow control in both modes).
const KEYS: &[u8] = &[
    b'a', b'B', b'7', b'_', b'.', b'-', b';', b',', b' ', b'\t', 0xc3, 0xa9, 0xe2, 0x82, 0xac,
    0xff, 0x7f, 0x08, 0x15, 0x17, 0x16, 0x12, 0x14, 0x0f, 0x04, 0x03, 0x19, 0x1a, 0x1c, b'\r',
    b'\n', 0,
];

/// A small generator with a fixed seed, so a failure repeats.
struct Rolls(u64);

impl Rolls {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// What the prompt makes of the reads: the same function the prompt uses.
fn taken(reads: Vec<Vec<u8>>) -> (Option<bool>, Vec<u8>) {
    let mut entry = super::super::Entry::new(false);
    for read in reads {
        if let Some(done) = entry.take(&read) {
            return (Some(done.is_ok()), entry.line().to_vec());
        }
    }
    (None, entry.line().to_vec())
}

#[test]
fn the_same_keys_give_what_canonical_mode_gives() {
    let pty = Pty::new();
    let mut rolls = Rolls(0x2593_2593_2593_2593);
    for (name, settings) in variants(pty.settings()) {
        for _ in 0..3000 {
            let length = 1 + rolls.below(14);
            let mut keys: Vec<u8> = (0..length).map(|_| KEYS[rolls.below(KEYS.len())]).collect();
            // two ends, so that one taken literally still leaves an end of line
            keys.extend_from_slice(b"\n\n");
            let kernel = taken(pty.canonical(&settings, &keys));
            assert_eq!(
                taken(pty.edited(&settings, &keys)),
                kernel,
                "{name}: keys {keys:x?}"
            );
        }
    }
}

#[test]
fn a_line_past_what_is_held_still_ends_and_can_still_be_killed() {
    let settings = Pty::new().settings();
    let edited = |keys: &[u8]| {
        let mut edit = LineEdit::new(settings);
        keys.iter()
            .filter_map(|&k| edit.press(k).map(<[u8]>::to_vec))
            .collect::<Vec<_>>()
    };
    let mut keys = vec![b'z'; HELD * 2];
    keys.push(b'\n');
    let reads = edited(&keys);
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0].len(), HELD);
    assert_eq!(reads[0].last(), Some(&b'\n'));

    keys.pop();
    keys.extend_from_slice(b"\x15ab\n");
    assert_eq!(edited(&keys), vec![b"ab\n".to_vec()]);
}

#[test]
fn the_buffer_never_grows() {
    let mut edit = LineEdit::new(Pty::new().settings());
    let before = edit.held.as_ptr();
    for _ in 0..HELD * 2 {
        edit.press(b'z');
    }
    edit.press(b'\n');
    assert_eq!(edit.held.capacity(), HELD);
    assert_eq!(edit.held.as_ptr(), before);
}

//! The one place a passphrase is read: a real terminal, with echo off (#1233).
//!
//! It reads standard input when that is a terminal, and otherwise the process's CONTROLLING terminal (`/dev/tty`),
//! so a person who pipes something into a command is still asked at their own terminal. It never reads the
//! environment, an argument, or standard input that is a file or a pipe: a process with no terminal at all (an
//! agent's command, a detached or double-forked process, `setsid`) has no controlling terminal and is refused.
//! A process that makes a pseudo-terminal of its own can be asked; it is then refused for not knowing the
//! passphrase, which is the point.
//!
//! What this does NOT do: a program started from the person's own terminal inherits it as its controlling
//! terminal, so it can trigger a prompt there even with a pipe (or nothing) on standard input. It still cannot
//! answer it. The defence is the person reading the prompt, which names the exact command the passphrase approves;
//! typed-back confirmations and the admin shell never take a pipe (`klatch admin shell` needs standard input itself
//! to be a terminal). SECURITY.md says the same.

use super::{Prompt, ProofError};
use std::os::fd::{AsRawFd, OwnedFd};
use zeroize::Zeroizing;

#[cfg(target_os = "macos")]
mod line_edit;

/// The longest line read; a longer one is refused without being kept.
pub(super) const MAX_LINE: usize = 1024;

pub struct TtyPrompt;

/// Whether two descriptors are the same device node: the same device and inode and, for a terminal, the same
/// terminal. Two fds opened on one pty slave by different paths agree; a pty someone else made does not.
fn same_device(a: i32, b: i32) -> bool {
    // SAFETY: fstat fills a plain struct for a descriptor.
    unsafe {
        let mut sa: libc::stat = std::mem::zeroed();
        let mut sb: libc::stat = std::mem::zeroed();
        libc::fstat(a, &mut sa) == 0
            && libc::fstat(b, &mut sb) == 0
            && sa.st_dev == sb.st_dev
            && sa.st_ino == sb.st_ino
            && sa.st_rdev == sb.st_rdev
    }
}

/// Whether `fd` is `/dev/null`.
fn is_dev_null(fd: i32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(null) = std::fs::metadata("/dev/null") else {
        return false;
    };
    // SAFETY: fstat fills a plain struct for a descriptor.
    unsafe {
        let mut s: libc::stat = std::mem::zeroed();
        libc::fstat(fd, &mut s) == 0
            && (s.st_mode & libc::S_IFMT) == libc::S_IFCHR
            && s.st_rdev as u64 == null.rdev()
    }
}

/// For an act that prints a secret or stored text: standard output must be this process's controlling terminal AND
/// the very terminal the passphrase and the confirmation are read from and written to (the same device, found with
/// `fstat`, so a pty in another session that merely IS a terminal does not count), and standard error must be that
/// terminal or `/dev/null`. It stops a program that gives its own pty to standard output while the person's terminal
/// is the prompt, or captures standard error through a pipe. It does NOT stop a program that relays or hosts the
/// WHOLE terminal the person types at (SECURITY.md).
pub fn output_is_the_prompt_terminal() -> bool {
    // With standard input a terminal, the prompt is on standard input, so standard output must be that very device.
    // Otherwise the prompt is on `/dev/tty`, the controlling terminal, and a descriptor that IS the controlling
    // terminal (`is_controlling_tty`, by session) is that same terminal; comparing inode numbers there would refuse
    // it, because `/dev/tty` is a different node from the real device (#1285).
    // SAFETY: isatty only inspects the descriptor.
    let stdin_is_tty = unsafe { libc::isatty(0) } == 1;
    is_controlling_tty(1)
        && (!stdin_is_tty || same_device(0, 1))
        && open_tty().is_ok()
        && (same_device(2, 1) || is_dev_null(2))
}

/// For the admin shell: standard input and output must both be this process's controlling terminal and one device.
pub fn input_and_output_are_one_terminal() -> bool {
    is_controlling_tty(0) && is_controlling_tty(1) && same_device(0, 1)
}

/// Whether descriptor `fd` IS this process's controlling terminal: a terminal, and the one whose session is ours.
/// A pty an agent made for itself and handed to a child as standard input or output is a terminal too, but not the
/// controlling one (the person's is), so this tells them apart: a person approving a prompt on their own terminal
/// must not have the answer written to a pty someone else holds the other end of.
pub fn is_controlling_tty(fd: i32) -> bool {
    // SAFETY: these only inspect the descriptor and the process.
    unsafe {
        libc::isatty(fd) == 1 && libc::tcgetpgrp(fd) >= 0 && libc::tcgetsid(fd) == libc::getsid(0)
    }
}

/// The label of this process's controlling terminal (cleaned by `terminal::current`): `tty/s<session id>` (`tty/s4121`),
/// or `none` when the process has no terminal (it cannot be asked anyway, so nothing is charged to it).
///
/// The failure limit counts per label, so the label of one terminal must be one string however it is reached and
/// whatever fails (#2050). It is built from the session id alone: a session has at most one controlling terminal, and
/// a descriptor counts as that terminal only when it belongs to our session (`is_controlling_tty`), so the session
/// names the terminal. No device name is used: `ttyname_r` can fail under load or on a pty, and a label that then lost
/// its device was a fresh count, which bypassed the lock. Standard descriptors and `/dev/tty` give the same label.
pub fn terminal_label() -> String {
    // SAFETY: getsid(0) only inspects this process.
    let sid = unsafe { libc::getsid(0) };
    label_with(sid, is_controlling_tty, || {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .is_ok()
    })
}

/// The label for session `sid`, given how to ask whether a standard descriptor is the controlling terminal and
/// whether `/dev/tty` opens (the seam the tests use). A failed session lookup (`-1`) gives one fixed label that every
/// such caller shares, so it is counted together and never escapes the count with a label of its own.
pub(super) fn label_with(
    sid: i32,
    is_controlling: impl Fn(i32) -> bool,
    dev_tty_opens: impl Fn() -> bool,
) -> String {
    if [0, 1, 2].into_iter().any(is_controlling) || dev_tty_opens() {
        format!("tty/s{sid}")
    } else {
        "none".into()
    }
}

/// A terminal to ask on: standard input, or the controlling terminal.
struct Tty {
    fd: i32,
    // keeps a `/dev/tty` descriptor open, and closes it
    _own: Option<OwnedFd>,
}

fn open_tty() -> Result<Tty, ProofError> {
    // SAFETY: isatty only inspects the descriptor.
    if unsafe { libc::isatty(0) } == 1 {
        return Ok(Tty { fd: 0, _own: None });
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| ProofError::NoTerminal)?;
    // SAFETY: as above, on the descriptor just opened.
    if unsafe { libc::isatty(file.as_raw_fd()) } != 1 {
        return Err(ProofError::NoTerminal);
    }
    let own: OwnedFd = file.into();
    Ok(Tty {
        fd: own.as_raw_fd(),
        _own: Some(own),
    })
}

fn write_all(fd: i32, text: &str) {
    let mut bytes = text.as_bytes();
    while !bytes.is_empty() {
        // SAFETY: the pointer and length are of a live slice.
        let n = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        if n <= 0 {
            return;
        }
        bytes = &bytes[n as usize..];
    }
}

/// Echo and signal keys off for the read, the old settings back on drop. Signals are off so that a Ctrl-C arrives
/// as a character (and aborts the read) instead of killing the process with the terminal still silent.
struct Silent {
    fd: i32,
    saved: libc::termios,
    old_actions: [libc::sigaction; SIGNALS.len()],
}

/// The signals that end the process from outside while the prompt is up (#1278). SIGKILL cannot be caught.
const SIGNALS: [i32; 4] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT];

/// The terminal settings the signal handler puts back. Written before `SIGNAL_FD` is set and read only after it is
/// seen set, so the handler never reads a half-written value; the prompt is one at a time per process.
struct SavedForSignal(std::cell::UnsafeCell<std::mem::MaybeUninit<libc::termios>>);
// SAFETY: see the ordering described above; there is no other access.
unsafe impl Sync for SavedForSignal {}
static SIGNAL_SAVED: SavedForSignal =
    SavedForSignal(std::cell::UnsafeCell::new(std::mem::MaybeUninit::uninit()));
static SIGNAL_FD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Put the terminal back, then let the signal do what it would have done: default action, re-raised. Only
/// async-signal-safe calls (`tcsetattr`, `signal`, `raise`).
extern "C" fn restore_and_reraise(sig: libc::c_int) {
    use std::sync::atomic::Ordering;
    let fd = SIGNAL_FD.load(Ordering::Acquire);
    if fd >= 0 {
        // SAFETY: SIGNAL_SAVED was written before the fd was published.
        unsafe {
            libc::tcsetattr(fd, libc::TCSAFLUSH, (*SIGNAL_SAVED.0.get()).as_ptr());
            libc::signal(sig, libc::SIG_DFL);
            libc::raise(sig);
        }
    }
}

impl Silent {
    fn on(fd: i32) -> Result<Self, ProofError> {
        // SAFETY: termios is plain data; tcgetattr fills it.
        let mut saved: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut saved) } != 0 {
            return Err(ProofError::NoTerminal);
        }
        let mut quiet = saved;
        quiet.c_lflag &= !(libc::ECHO | libc::ISIG);
        quiet.c_lflag |= libc::ICANON;
        // macOS drops the end of a line over 1024 bytes in canonical mode, so the keys are edited here (#2593)
        #[cfg(target_os = "macos")]
        line_edit::key_by_key(&mut quiet);
        // TCSAFLUSH also throws away anything typed (or injected) before this moment
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &quiet) } != 0 {
            return Err(ProofError::NoTerminal);
        }
        // SAFETY: published before the handlers can run; see `SavedForSignal`.
        unsafe { (*SIGNAL_SAVED.0.get()).write(saved) };
        SIGNAL_FD.store(fd, std::sync::atomic::Ordering::Release);
        // SAFETY: sigaction takes plain structs; the handler is async-signal-safe.
        let old_actions = unsafe {
            let mut act: libc::sigaction = std::mem::zeroed();
            act.sa_sigaction = restore_and_reraise as extern "C" fn(libc::c_int) as usize;
            libc::sigemptyset(&mut act.sa_mask);
            let mut old = [std::mem::zeroed::<libc::sigaction>(); SIGNALS.len()];
            for (i, sig) in SIGNALS.iter().enumerate() {
                libc::sigaction(*sig, &act, &mut old[i]);
            }
            old
        };
        Ok(Self {
            fd,
            saved,
            old_actions,
        })
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        // SAFETY: restores the settings and the signal actions read in `on`.
        unsafe {
            for (i, sig) in SIGNALS.iter().enumerate() {
                libc::sigaction(*sig, &self.old_actions[i], std::ptr::null_mut());
            }
            SIGNAL_FD.store(-1, std::sync::atomic::Ordering::Release);
            libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.saved);
        };
    }
}

/// One line as the prompt takes it from what the terminal's reads return.
struct Entry {
    /// Allocated to its largest size first, so it never reallocates and leaves a copy behind, and wiped when dropped.
    line: Zeroizing<Vec<u8>>,
    overflow: bool,
    echo: bool,
}

impl Entry {
    fn new(echo: bool) -> Self {
        Self {
            line: Zeroizing::new(Vec::with_capacity(MAX_LINE)),
            overflow: false,
            echo,
        }
    }

    /// Take what one read returned (nothing means end of input). `Some` ends the prompt.
    fn take(&mut self, read: &[u8]) -> Option<Result<(), ProofError>> {
        if read.is_empty() {
            return Some(Err(ProofError::Aborted));
        }
        for &b in read {
            match b {
                b'\n' => return Some(Ok(())),
                // Ctrl-C or Ctrl-D typed as a character: stop
                3 | 4 if !self.echo => return Some(Err(ProofError::Aborted)),
                _ if self.line.len() >= MAX_LINE => self.overflow = true,
                _ => self.line.push(b),
            }
        }
        None
    }

    #[cfg(all(test, target_os = "macos"))]
    fn line(&self) -> &[u8] {
        &self.line
    }
}

/// One byte from the terminal; `None` at end of input or on an error.
fn read_byte(fd: i32) -> Option<u8> {
    let mut b = 0u8;
    // SAFETY: reads one byte into a live local.
    let n = unsafe { libc::read(fd, (&mut b as *mut u8).cast(), 1) };
    (n > 0).then_some(b)
}

/// Read until the line ends, with the terminal in canonical mode: the kernel edits the line.
fn read_canonical(fd: i32, entry: &mut Entry) -> Result<(), ProofError> {
    loop {
        let b = read_byte(fd);
        if let Some(done) = entry.take(b.as_slice()) {
            return done;
        }
    }
}

/// Read a hidden line. `quiet` is the terminal as the prompt set it.
#[cfg(not(target_os = "macos"))]
fn read_hidden(_quiet: &Silent, fd: i32, entry: &mut Entry) -> Result<(), ProofError> {
    read_canonical(fd, entry)
}

/// Read a hidden line key by key and edit it here (`line_edit`).
#[cfg(target_os = "macos")]
fn read_hidden(quiet: &Silent, fd: i32, entry: &mut Entry) -> Result<(), ProofError> {
    let mut edit = line_edit::LineEdit::new(quiet.saved);
    loop {
        // a terminal that gives nothing more is end of input, with whatever was typed thrown away
        let Some(key) = read_byte(fd) else {
            return Err(ProofError::Aborted);
        };
        if let Some(done) = edit.press(key).and_then(|read| entry.take(read)) {
            return done;
        }
    }
}

/// Read an echoed line key by key and draw it here (`line_edit::echo`).
#[cfg(target_os = "macos")]
fn read_echoed(quiet: &Silent, fd: i32, entry: &mut Entry) -> Result<(), ProofError> {
    line_edit::echo::read_echoed(quiet.saved, || read_byte(fd), |t| write_all(fd, t), entry)
}

/// Read one line from the terminal. With `echo` off the typed text is not shown (a secret); on, it is (a confirmation).
fn read_tty_line(label: &str, echo: bool) -> Result<Zeroizing<Vec<u8>>, ProofError> {
    let tty = open_tty()?;
    let mut entry = Entry::new(echo);
    {
        // macOS drops the end of a long line in canonical mode, so an echoed line is read key by key too (#2599)
        let quiet = if echo && !cfg!(target_os = "macos") {
            None
        } else {
            Some(Silent::on(tty.fd)?)
        };
        if echo {
            // anything typed ahead, or injected, before the prompt is thrown away either way
            // SAFETY: flushes the input queue of a terminal descriptor.
            unsafe { libc::tcflush(tty.fd, libc::TCIFLUSH) };
        }
        write_all(tty.fd, &format!("{label}: "));
        let read = match &quiet {
            #[cfg(target_os = "macos")]
            Some(quiet) if echo => read_echoed(quiet, tty.fd, &mut entry),
            Some(quiet) => read_hidden(quiet, tty.fd, &mut entry),
            None => read_canonical(tty.fd, &mut entry),
        };
        // an Enter that is not echoed is not shown, and an abort has not ended the line
        if quiet.is_some() || read.is_err() {
            write_all(tty.fd, "\n");
        }
        read?;
    }
    if entry.overflow {
        return Err(ProofError::Wrong);
    }
    let mut line = entry.line;
    while line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(line)
}

impl Prompt for TtyPrompt {
    fn secret(&mut self, label: &str) -> Result<Zeroizing<String>, ProofError> {
        let mut line = read_tty_line(label, false)?;
        // the Vec moves into the String (no copy) and the String is wiped when dropped
        let text = String::from_utf8(std::mem::take(&mut *line)).map_err(|_| ProofError::Wrong)?;
        Ok(Zeroizing::new(text))
    }

    fn notice(&mut self, text: &str) {
        eprintln!("{text}");
    }

    fn line(&mut self, label: &str) -> Result<String, ProofError> {
        let line = read_tty_line(label, true).map_err(ProofError::at_a_confirmation)?;
        String::from_utf8(line.to_vec()).map_err(|_| ProofError::Wrong.at_a_confirmation())
    }
}

/// The recovery code for `admin recover` (#2246): never an argument. A terminal on standard input is asked with echo
/// off; a pipe or a file on standard input gives one line (for a script, `recover < code-file`). A terminal must exist
/// either way (the typed confirmation needs it), checked before standard input is read. The text of a refusal never
/// holds what was read.
pub fn read_recovery_code() -> Result<Zeroizing<String>, ProofError> {
    read_private_line(
        "recovery code (typed, not shown)",
        "no recovery code was read from standard input; give it as one line on standard input (`klatch admin recover < code-file`) or run the command in a terminal and type it when asked",
        ProofError::WrongCode,
    )
    .map_err(ProofError::at_a_code_prompt)
}

/// The scrub term for `admin scrub-add` (#2269): private text, never an argument, read the way the recovery code is (a
/// terminal asks with echo off; a pipe or a file gives one line). The text of a refusal never holds what was read.
///
/// An entry that cannot be taken (not UTF-8, or too long at a terminal) comes back from the reader as `Wrong`, which
/// does not know what was asked for; here it is the scrub term, never a "wrong passphrase" (#2570).
pub fn read_scrub_term() -> Result<Zeroizing<String>, ProofError> {
    read_private_line(
        "scrub term (typed, not shown)",
        "no scrub term was read from standard input; give it as one line on standard input (`klatch admin scrub-add NAME < term-file`) or run the command in a terminal and type it when asked",
        ProofError::Rejected(format!(
            "the scrub term is longer than {MAX_LINE} bytes; nothing was changed"
        )),
    )
    .map_err(|e| match e.at_a_scrub_prompt() {
        ProofError::Wrong => ProofError::Rejected(format!(
            "the scrub term is not UTF-8 text, or is longer than {MAX_LINE} bytes; nothing was changed"
        )),
        other => other,
    })
}

/// One private line: standard input when it is a terminal (asked with echo off), else one line of a pipe or a file.
/// A terminal must exist either way, checked before standard input is read. `none_read` is the refusal when the line
/// is empty and `too_long` the one when it runs past `MAX_LINE`; neither holds what was read.
fn read_private_line(
    label: &str,
    none_read: &str,
    too_long: ProofError,
) -> Result<Zeroizing<String>, ProofError> {
    open_tty()?;
    // SAFETY: isatty only inspects the descriptor.
    if unsafe { libc::isatty(0) } == 1 {
        return TtyPrompt.secret(label);
    }
    let mut line = Zeroizing::new(Vec::<u8>::with_capacity(MAX_LINE));
    let mut overflow = false;
    loop {
        let mut b = 0u8;
        // SAFETY: reads one byte into a live local.
        let n = unsafe { libc::read(0, (&mut b as *mut u8).cast(), 1) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if n <= 0 || b == b'\n' {
            break;
        }
        if line.len() >= MAX_LINE {
            overflow = true;
        } else {
            line.push(b);
        }
    }
    while matches!(line.last(), Some(b'\r' | b' ')) {
        line.pop();
    }
    if line.is_empty() {
        return Err(ProofError::Rejected(none_read.into()));
    }
    if overflow {
        return Err(too_long);
    }
    let text = String::from_utf8(std::mem::take(&mut *line)).map_err(|_| ProofError::Wrong)?;
    Ok(Zeroizing::new(text))
}

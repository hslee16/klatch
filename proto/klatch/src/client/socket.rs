//! The Rust client over the klatch-server daemon's Unix socket (#1095, feature `client-socket`). This is the only file of
//! the `klatch` crate that names a socket type, and only `UnixStream`: it connects to a path on this machine and listens
//! for nothing. The feature is in no default feature (`cli`, `client` and `default` never turn it on), so the shipped
//! `klatch` binary does not contain this code; `tests/no_telemetry.rs` pins both facts.

use super::{Client, Error, Identity, Result};
use crate::domain::shown_path;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;

impl Client {
    /// Connect to a `klatch-server daemon --socket PATH` and say who you are (`identity`, the `identify` first
    /// request). The hello is read first, as over stdio; `member` and `attribution` are then what the daemon
    /// answered. A refused identity is an `Error::Api` with code `identity.refused` (the message never repeats the
    /// name or the token); a path nobody listens on is an `Error::Session`. [`Client::close`] shuts the socket and
    /// waits for the daemon to end the session; it answers 0.
    ///
    /// Before anything is sent (the bearer included) the peer's uid is read from the kernel and must equal this
    /// process's effective uid; a socket owned by another user is an `Error::Session` and the bearer never leaves
    /// (#2872).
    pub fn connect_socket(path: &Path, identity: &Identity) -> Result<Self> {
        let stream = UnixStream::connect(path).map_err(|e| {
            Error::Session(format!("could not connect to {}: {e}", shown_path(path)))
        })?;
        check_server_uid(&stream, my_uid(), path)?;
        let dup = |s: &UnixStream| {
            s.try_clone()
                .map_err(|e| Error::Session(format!("could not use the socket: {e}")))
        };
        let (reader, writer) = (dup(&stream)?, dup(&stream)?);
        let shutdown = Box::new(move || {
            let _ = stream.shutdown(Shutdown::Write);
        });
        Self::over(reader, writer, shutdown, identity)
    }
}

/// This process's effective uid.
fn my_uid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: geteuid has no preconditions and cannot fail
    unsafe { geteuid() }
}

/// Refuse the socket unless its server runs as `want` (an `Error::Session` that names the path and never repeats a
/// uid). Reads the kernel's record of the peer; writes nothing.
fn check_server_uid(stream: &UnixStream, want: u32, path: &Path) -> Result<()> {
    let got = peer_uid(stream).map_err(|e| {
        Error::Session(format!(
            "could not check who owns the socket at {}: {e}",
            shown_path(path)
        ))
    })?;
    if got != want {
        return Err(Error::Session(format!(
            "the socket at {} is owned by another user; not sending the bearer",
            shown_path(path)
        )));
    }
    Ok(())
}

/// The effective uid of the process on the other end of a connected Unix socket, from the kernel (SO_PEERCRED).
/// The constants are Linux's on x86 and Arm; the declarations are local so the feature needs no other crate.
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "x86",
        target_arch = "arm"
    )
))]
fn peer_uid(stream: &UnixStream) -> std::io::Result<u32> {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    struct Cred {
        pid: i32,
        uid: u32,
        gid: u32,
    }
    unsafe extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, val: *mut Cred, len: *mut u32) -> i32;
    }
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;
    let mut cred = Cred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<Cred>() as u32;
    // SAFETY: the fd is open for the life of `stream`; `cred` and `len` are valid for the call
    let rc = unsafe {
        getsockopt(
            stream.as_raw_fd(),
            SOL_SOCKET,
            SO_PEERCRED,
            &mut cred,
            &mut len,
        )
    };
    if rc == 0 {
        Ok(cred.uid)
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// The effective uid of the process on the other end of a connected Unix socket, from the kernel (getpeereid).
#[cfg(any(
    target_os = "macos",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
fn peer_uid(stream: &UnixStream) -> std::io::Result<u32> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn getpeereid(fd: i32, euid: *mut u32, egid: *mut u32) -> i32;
    }
    let (mut uid, mut gid) = (0u32, 0u32);
    // SAFETY: the fd is open for the life of `stream`; the out pointers are valid for the call
    let rc = unsafe { getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    if rc == 0 {
        Ok(uid)
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Any other system: no way to read the peer, so no connect (the bearer is never sent unchecked).
#[cfg(not(any(
    all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "x86",
            target_arch = "arm"
        )
    ),
    target_os = "macos",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
)))]
fn peer_uid(_stream: &UnixStream) -> std::io::Result<u32> {
    Err(std::io::Error::other("this system cannot name the peer"))
}

#[cfg(test)]
mod uid_tests {
    use super::*;

    /// #2872: a server of another uid is refused, with an error that names the path and no uid.
    #[test]
    fn a_server_of_another_uid_is_refused() {
        let (a, _b) = UnixStream::pair().unwrap();
        let e = check_server_uid(&a, my_uid().wrapping_add(1), Path::new("/x/k.sock"))
            .expect_err("an error");
        assert!(matches!(e, Error::Session(_)), "{e}");
        assert!(e.to_string().contains("owned by another user"), "{e}");
        assert!(e.to_string().contains("/x/k.sock"), "{e}");
    }

    #[test]
    fn a_server_of_our_own_uid_is_accepted() {
        let (a, _b) = UnixStream::pair().unwrap();
        check_server_uid(&a, my_uid(), Path::new("/x/k.sock")).unwrap();
    }

    #[test]
    fn the_peer_of_a_pair_made_here_is_this_uid() {
        let (a, _b) = UnixStream::pair().unwrap();
        assert_eq!(peer_uid(&a).unwrap(), my_uid());
    }
}

#[cfg(test)]
mod path_echo_tests {
    use super::*;
    use crate::domain::path_echo_fixture::{clean, nasty_gone};

    /// #1805: the socket path is a flag of the caller; the error that names it must not carry a raw escape.
    #[test]
    fn a_socket_nobody_listens_on_is_named_escaped() {
        let e = Client::connect_socket(&nasty_gone().join("k.sock"), &Identity::none())
            .err()
            .expect("an error");
        assert!(matches!(e, Error::Session(_)));
        clean(&e.to_string());
    }
}

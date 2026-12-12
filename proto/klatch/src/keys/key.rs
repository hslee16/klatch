use zeroize::Zeroizing;

/// The length of every key, in bytes.
pub const KEY_LEN: usize = 32;

/// A secret key. It cannot be printed or copied by accident, compares in constant time and is wiped when dropped.
pub struct Key(Zeroizing<[u8; KEY_LEN]>);

impl Key {
    /// A fresh random key from the operating system.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(&mut *bytes)?;
        Ok(Self(bytes))
    }

    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// A key from exactly `KEY_LEN` bytes, copied straight into the wiped array (no plain array passes through the
    /// caller's frame); `None` for any other length.
    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != KEY_LEN {
            return None;
        }
        let mut out = Zeroizing::new([0u8; KEY_LEN]);
        out.copy_from_slice(bytes);
        Some(Self(out))
    }

    /// The key as bytes. Handle with care: do not log it, print it or put it in a command line.
    pub fn expose(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// The key as SQLCipher's raw-key pragma value, `x'<64 hex digits>'`.
    pub fn sqlcipher_pragma(&self) -> Zeroizing<String> {
        let mut s = Zeroizing::new(String::with_capacity(3 + KEY_LEN * 2));
        s.push_str("x'");
        push_hex(&mut s, &*self.0);
        s.push('\'');
        s
    }
}

/// Append `bytes` as lowercase hex digits to `out` without a plain temporary per byte (`format!` would leave each
/// digit pair in an unwiped `String`, #2248). `out` must already be a wiped buffer with room reserved, or it may
/// reallocate and leave the old copy behind.
pub(crate) fn push_hex(out: &mut String, bytes: &[u8]) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 15)]));
    }
}

/// One hex digit, ASCII only: `u8::from_str_radix` also takes a leading `+`, which let `+f+f...` pass for a key.
pub(crate) fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Open `path` to read key material from: never through a symbolic link, and without blocking (a FIFO with no writer
/// would hold the program), close-on-exec. Everything about the file is then judged on this descriptor with
/// `fault_of`, so the file that was checked is the file that is read (#2252).
pub(crate) fn open_secret_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
}

/// Whether `e`, from `open_secret_file`, is the refusal to follow a symbolic link.
pub(crate) fn is_symlink_refusal(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(libc::ELOOP)
}

/// What is wrong with a file that holds key material.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// A FIFO, a device, a directory: anything but a regular file.
    NotRegular,
    /// Owned by another user, who could have written whatever it holds.
    NotOurs,
    /// Readable (or writable) by group or other, with this mode: no longer secret.
    Loose(u32),
}

/// The fault of a file with these properties, `None` when it is a regular file owned by `euid` that no one else can
/// reach. Pure, so a test can try an owner it could not create.
pub(crate) fn fault(is_file: bool, uid: u32, mode: u32, euid: u32) -> Option<Fault> {
    if !is_file {
        Some(Fault::NotRegular)
    } else if uid != euid {
        Some(Fault::NotOurs)
    } else if mode & 0o077 != 0 {
        Some(Fault::Loose(mode & 0o777))
    } else {
        None
    }
}

/// `fault` of the file behind an open descriptor, for the user running this process.
pub(crate) fn fault_of(file: &std::fs::File) -> std::io::Result<Option<Fault>> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    // SAFETY: geteuid has no preconditions and cannot fail
    let euid = unsafe { libc::geteuid() };
    Ok(fault(meta.is_file(), meta.uid(), meta.mode(), euid))
}

/// Read at most `cap` bytes of secret material from `r` into a buffer that is wiped when dropped. The buffer is sized
/// once up front, so growing it never leaves an unwiped copy of the first part behind (what `std::fs::read` does).
/// More than `cap` bytes is an error, not a truncation.
pub(crate) fn read_secret(
    r: &mut impl std::io::Read,
    cap: usize,
) -> std::io::Result<Zeroizing<Vec<u8>>> {
    read_secret_sized(r, cap, cap as u64)
}

/// `read_secret` for a source whose length is known (the open file's length): the buffer is `min(len_hint, cap) + 1`
/// bytes, not `cap + 1`, so a bundle of a few hundred bytes does not zero-fill and later wipe a mebibyte on every read
/// (#2763). The one extra byte still shows a source longer than expected. A source that grew after its length was
/// read fills the buffer and is an `InvalidData` error, never a truncation: the buffer is not grown, because growing
/// it would leave an unwiped copy of the first part (#2248, #2273). A source that shrank reads what is left.
pub(crate) fn read_secret_sized(
    r: &mut impl std::io::Read,
    cap: usize,
    len_hint: u64,
) -> std::io::Result<Zeroizing<Vec<u8>>> {
    let size = len_hint.min(cap as u64) as usize + 1;
    let mut buf = Zeroizing::new(vec![0u8; size]);
    let mut filled = 0;
    while filled < buf.len() {
        match r.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    if filled == buf.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "longer than a key file can be",
        ));
    }
    buf.truncate(filled);
    Ok(buf)
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        // constant time, from an audited crate: no early exit on the first differing byte
        use subtle::ConstantTimeEq;
        self.0.ct_eq(&*other.0).into()
    }
}
impl Eq for Key {}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_keys_differ_and_have_the_full_length() {
        let (a, b) = (Key::generate().unwrap(), Key::generate().unwrap());
        assert_ne!(a, b);
        assert_eq!(a.expose().len(), KEY_LEN);
        assert!(a.expose().iter().any(|b| *b != 0), "an all-zero key");
    }

    #[test]
    fn a_key_never_prints_its_bytes() {
        let k = Key::from_bytes([0xAB; KEY_LEN]);
        let shown = format!("{k:?} {k:#?}");
        assert!(!shown.contains("ab") && !shown.contains("171"), "{shown}");
        assert!(shown.contains("redacted"));
    }

    #[test]
    fn equality_compares_every_byte() {
        let mut other = [7u8; KEY_LEN];
        let k = Key::from_bytes([7u8; KEY_LEN]);
        assert_eq!(k, Key::from_bytes(other));
        other[KEY_LEN - 1] ^= 1;
        assert_ne!(k, Key::from_bytes(other));
        other[KEY_LEN - 1] ^= 1;
        other[0] ^= 1;
        assert_ne!(k, Key::from_bytes(other));
    }

    #[test]
    fn from_slice_takes_exactly_a_key_length() {
        assert!(Key::from_slice(&[3u8; KEY_LEN]).unwrap() == Key::from_bytes([3u8; KEY_LEN]));
        for len in [0, 1, KEY_LEN - 1, KEY_LEN + 1] {
            assert!(Key::from_slice(&vec![3u8; len]).is_none(), "{len}");
        }
    }

    #[test]
    fn a_key_file_is_judged_on_kind_then_owner_then_mode() {
        let me = 501;
        assert_eq!(fault(true, me, 0o600, me), None);
        assert_eq!(fault(true, me, 0o400, me), None);
        // not a regular file, whatever else is true of it
        assert_eq!(fault(false, me, 0o600, me), Some(Fault::NotRegular));
        assert_eq!(fault(false, 0, 0o777, me), Some(Fault::NotRegular));
        // another owner, even with a private mode (root included: it could have written the file)
        assert_eq!(fault(true, me + 1, 0o600, me), Some(Fault::NotOurs));
        assert_eq!(fault(true, 0, 0o600, me), Some(Fault::NotOurs));
        // any group or other bit
        for mode in [0o640, 0o604, 0o660, 0o606, 0o644, 0o666, 0o610, 0o601] {
            assert_eq!(
                fault(true, me, mode, me),
                Some(Fault::Loose(mode)),
                "{mode:o}"
            );
        }
        // the file-type bits of a raw st_mode are not part of the reported mode
        assert_eq!(fault(true, me, 0o100644, me), Some(Fault::Loose(0o644)));
    }

    #[test]
    fn push_hex_is_lowercase_two_digits_per_byte() {
        let mut s = String::new();
        push_hex(&mut s, &[0x00, 0x0f, 0xa5, 0xff]);
        assert_eq!(s, "000fa5ff");
        push_hex(&mut s, &[]);
        assert_eq!(s, "000fa5ff");
    }

    #[test]
    fn read_secret_reads_up_to_the_cap_and_refuses_more() {
        let got = read_secret(&mut &[9u8; 32][..], 32).unwrap();
        assert_eq!(&got[..], &[9u8; 32][..]);
        assert_eq!(read_secret(&mut &[][..], 32).unwrap().len(), 0);
        let err = read_secret(&mut &[9u8; 33][..], 32).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    /// A reader that answers one scripted step per call, and fails the call after the last.
    struct Script(Vec<Result<usize, std::io::ErrorKind>>);

    impl std::io::Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            let n = self.0.remove(0)?;
            buf[..n].fill(9);
            Ok(n)
        }
    }

    #[test]
    fn an_interrupted_read_is_tried_again() {
        let mut r = Script(vec![
            Ok(2),
            Err(std::io::ErrorKind::Interrupted),
            Ok(2),
            Ok(0),
        ]);
        assert_eq!(&read_secret(&mut r, 8).unwrap()[..], &[9u8; 4][..]);
    }

    #[test]
    fn a_read_that_fails_for_another_reason_is_reported_and_not_tried_again() {
        // the steps after the failure would let a retry succeed with a short key
        let mut r = Script(vec![
            Ok(2),
            Err(std::io::ErrorKind::PermissionDenied),
            Ok(2),
            Ok(0),
        ]);
        let err = read_secret(&mut r, 8).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_full_buffer_is_not_read_into_again() {
        // cap + 1 bytes fill the buffer; one more call would meet the script's end and report that instead
        let err = read_secret(&mut Script(vec![Ok(9)]), 8).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    /// A reader that records how long a buffer each call was given (what the buffer cost is about) and serves `data`.
    struct Spy {
        data: Vec<u8>,
        offered: Vec<usize>,
    }

    impl std::io::Read for Spy {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.offered.push(buf.len());
            let n = buf.len().min(self.data.len());
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data.drain(..n);
            Ok(n)
        }
    }

    #[test]
    fn a_sized_read_allocates_the_hint_and_not_the_cap() {
        // #2763: a bundle of a few hundred bytes must not cost a 1 MiB zero-fill and wipe on every read
        let mut r = Spy {
            data: vec![7u8; 300],
            offered: vec![],
        };
        let got = read_secret_sized(&mut r, 1 << 20, 300).unwrap();
        assert_eq!(got.len(), 300);
        assert_eq!(
            r.offered[0], 301,
            "one byte more than the file, to see a longer one"
        );
    }

    #[test]
    fn a_hint_above_the_cap_is_clamped_to_the_cap() {
        let mut r = Spy {
            data: vec![7u8; 4],
            offered: vec![],
        };
        read_secret_sized(&mut r, 8, 1 << 40).unwrap();
        assert_eq!(r.offered[0], 9);
        let err = read_secret_sized(&mut &[9u8; 9][..], 8, 1 << 40).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_file_that_grew_after_its_length_was_read_is_an_error_not_a_truncation() {
        // the length said 4, the file now holds 10: the first 5 bytes must not be returned as the whole secret
        let err = read_secret_sized(&mut &[9u8; 10][..], 64, 4).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        let err = read_secret_sized(&mut &[9u8; 1][..], 64, 0).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_file_that_shrank_after_its_length_was_read_reads_what_is_there() {
        let got = read_secret_sized(&mut &[9u8; 3][..], 64, 10).unwrap();
        assert_eq!(&got[..], &[9u8; 3][..]);
    }

    #[test]
    fn only_the_refusal_to_follow_a_link_is_a_symlink_refusal() {
        let of = std::io::Error::from_raw_os_error;
        assert!(is_symlink_refusal(&of(libc::ELOOP)));
        for code in [libc::ENOENT, libc::EACCES, libc::ENOTDIR] {
            assert!(!is_symlink_refusal(&of(code)), "{code}");
        }
        assert!(!is_symlink_refusal(&std::io::ErrorKind::Other.into()));
    }

    /// What a test can see of "wiped when dropped": the key's own array, read back after its destructor ran. The
    /// array lives inside the `Key` (not on the heap), so the memory is still ours to read. A heap buffer
    /// (`Zeroizing<Vec>` or `Zeroizing<String>`) is freed by the same drop, and reading freed memory is not something
    /// a test may do, so for those the guarantee rests on the type (checked by the source guard in
    /// tests/keys_zeroized_buffers.rs) and not on an observation. Stack copies, allocator residue and swap cannot be
    /// observed from a test at all.
    #[test]
    fn a_key_is_zeroed_in_place_when_dropped() {
        let mut k = std::mem::ManuallyDrop::new(Key::from_bytes([0xAB; KEY_LEN]));
        let at = k.expose().as_ptr();
        unsafe { std::mem::ManuallyDrop::drop(&mut k) };
        let after: Vec<u8> = (0..KEY_LEN)
            .map(|i| unsafe { at.add(i).read_volatile() })
            .collect();
        assert_eq!(after, vec![0u8; KEY_LEN]);
    }

    #[test]
    fn the_sqlcipher_pragma_is_a_quoted_raw_hex_key() {
        let k = Key::from_bytes([0x0F; KEY_LEN]);
        let p = k.sqlcipher_pragma();
        assert_eq!(p.len(), 3 + 64);
        assert!(p.starts_with("x'0f0f") && p.ends_with("0f'"), "{}", p.len());
    }
}

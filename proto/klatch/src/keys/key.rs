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

/// `bytes` as hex in a buffer that is wiped when dropped.
pub(crate) fn hex_secret(bytes: &[u8]) -> Zeroizing<String> {
    let mut s = Zeroizing::new(String::with_capacity(bytes.len() * 2));
    push_hex(&mut s, bytes);
    s
}

/// Read at most `cap` bytes of secret material from `r` into a buffer that is wiped when dropped. The buffer is sized
/// once up front, so growing it never leaves an unwiped copy of the first part behind (what `std::fs::read` does).
/// More than `cap` bytes is an error, not a truncation.
pub(crate) fn read_secret(
    r: &mut impl std::io::Read,
    cap: usize,
) -> std::io::Result<Zeroizing<Vec<u8>>> {
    let mut buf = Zeroizing::new(vec![0u8; cap + 1]);
    let mut filled = 0;
    while filled < buf.len() {
        match r.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    if filled > cap {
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
    fn hex_secret_is_lowercase_two_digits_per_byte() {
        assert_eq!(hex_secret(&[0x00, 0x0f, 0xa5, 0xff]).as_str(), "000fa5ff");
        assert_eq!(hex_secret(&[]).as_str(), "");
    }

    #[test]
    fn read_secret_reads_up_to_the_cap_and_refuses_more() {
        let got = read_secret(&mut &[9u8; 32][..], 32).unwrap();
        assert_eq!(&got[..], &[9u8; 32][..]);
        assert_eq!(read_secret(&mut &[][..], 32).unwrap().len(), 0);
        let err = read_secret(&mut &[9u8; 33][..], 32).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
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

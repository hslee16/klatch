//! A worker's credential and key bundle (DESIGN section 32 item 13, #121): the token that proves which member a
//! process is, plus the store key and the label keys its clearance reaches, in one file readable only by its owner.
//! A launcher writes it and hands the process the path; the process never reads the keystore.
//!
//! What this is and is not: the token is a bearer credential the gateway issued, expires and can revoke, so a message
//! can honestly be marked verified. A format 1 bundle holds the store key because there is no daemon, so a hostile
//! process of the same user that has the file can open the database directly; a format 2 (keyless, #2853) bundle
//! holds no key (neither the store's nor a label's) and a worker with it refuses to open the store. It separates labels and attribution; it does
//! not isolate a hostile worker (that needs a separate OS user or a daemon).

use crate::domain::shown_path;
use crate::keys::{
    Error, Fault, KEY_LEN, Key, KeySource, fault_of, is_symlink_refusal, label_key_name, nibble,
    open_secret_file, push_hex, read_secret_sized,
};
use data_encoding::BASE32_NOPAD;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const TOKEN_PREFIX: &str = "KLATCH-CRED-";

/// The most a bundle file may hold (room for thousands of labels); a larger file is not one of ours.
const BUNDLE_MAX: usize = 1 << 20;

/// What a worker with a keyless bundle (#2853) is told when something tries to open the store itself.
pub const KEYLESS_REFUSAL: &str = "this worker's key bundle has no store key, so it does not open the store; use the gateway (the credential reaches the store only through klatch's gateway, which holds the key). Keyless workers are opt-in and the gateway path for them is not complete yet (#2853)";

/// A bearer credential: 32 random bytes. The gateway keeps only its hash.
pub struct Token(Zeroizing<[u8; KEY_LEN]>);

impl Token {
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut b = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(&mut *b)?;
        Ok(Self(b))
    }

    /// What the gateway stores and compares.
    pub fn hash(&self) -> [u8; 32] {
        let d = Sha256::digest([b"klatch credential v1".as_slice(), &*self.0].concat());
        d.into()
    }

    pub fn to_text(&self) -> Zeroizing<String> {
        let mut s = Zeroizing::new(String::with_capacity(TOKEN_PREFIX.len() + 60));
        self.push_text(&mut s);
        s
    }

    /// Append the token's text to `out` (a wiped buffer with room, so nothing is copied through a plain String).
    fn push_text(&self, out: &mut String) {
        out.push_str(TOKEN_PREFIX);
        BASE32_NOPAD.encode_append(&*self.0, out);
    }

    pub fn parse(text: &str) -> Option<Self> {
        let body = text.trim().strip_prefix(TOKEN_PREFIX)?;
        let room = BASE32_NOPAD.decode_len(body.len()).ok()?;
        let mut bytes = Zeroizing::new(vec![0u8; room]);
        let n = BASE32_NOPAD.decode_mut(body.as_bytes(), &mut bytes).ok()?;
        let mut arr = Zeroizing::new([0u8; KEY_LEN]);
        if n != KEY_LEN {
            return None;
        }
        arr.copy_from_slice(&bytes[..n]);
        Some(Self(arr))
    }

    /// Whether this token is the one whose hash is `stored`, compared in constant time.
    pub fn matches(&self, stored: &[u8]) -> bool {
        stored.len() == 32 && bool::from(self.hash().ct_eq(stored))
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

/// A failure on `path`, which came from `KLATCH_IDENTITY_FILE` or a flag and is printed escaped (#1809).
fn at(path: &Path, e: &std::io::Error) -> Error {
    Error::Store(format!("{}: {e}", shown_path(path)))
}

/// What a launcher hands a worker.
pub struct Bundle {
    pub member: String,
    pub token: Token,
    /// `None` for a keyless bundle (format 2, #2853): the worker holds its token only and reaches the store through
    /// the gateway, never by opening it.
    pub store_key: Option<Key>,
    /// Empty in a keyless bundle, which is refused if it has any: the daemon holds the label keys.
    pub label_keys: Vec<(String, Key)>,
}

fn unhex(s: &str) -> Option<Key> {
    if s.len() != KEY_LEN * 2 {
        return None;
    }
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    // byte-wise, like the Secret Service reply: `from_str_radix` takes a leading `+` and slices text (#2371)
    let (pairs, _) = s.as_bytes().as_chunks::<2>();
    for (o, pair) in out.iter_mut().zip(pairs) {
        *o = nibble(pair[0])? << 4 | nibble(pair[1])?;
    }
    Key::from_slice(&*out)
}

fn bad(msg: impl Into<String>) -> Error {
    Error::Bad(msg.into())
}

/// Create `path` (never replacing a file) and fill it. When the fill fails, the file this call created is removed, so a
/// failed write leaves no partial key material behind (#2375). A file that already existed is never touched: the
/// create is what refuses it, before anything is removed.
fn create_and_fill(
    path: &Path,
    fill: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<(), Error> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| at(path, &e))?;
    fill(&mut file).map_err(|e| {
        let _ = std::fs::remove_file(path);
        at(path, &e)
    })
}

impl Bundle {
    /// Write the bundle to `path`, readable only by its owner from the first byte, refusing to replace a file.
    pub fn write(&self, path: &Path) -> Result<(), Error> {
        let text = self.text();
        create_and_fill(path, |f| {
            f.write_all(text.as_bytes()).and_then(|()| f.sync_all())
        })
    }

    /// The bundle's file content. Apart from `write` so a test can see that the buffer never grew.
    fn text(&self) -> Zeroizing<String> {
        // every secret line is pushed piece by piece into one buffer sized up front: a formatting macro would leave
        // each line in a plain String, and growing the buffer would leave its first part behind (#2248)
        let size = 64
            + self.member.len()
            + (TOKEN_PREFIX.len() + 60)
            + self
                .label_keys
                .iter()
                .map(|(l, _)| 8 + l.len() + KEY_LEN * 2)
                .sum::<usize>()
            + KEY_LEN * 2;
        let mut text = Zeroizing::new(String::with_capacity(size));
        text.push_str(if self.store_key.is_some() {
            "klatch-bundle 1\nmember "
        } else {
            "klatch-bundle 2\nmember "
        });
        text.push_str(&self.member);
        text.push_str("\ntoken ");
        self.token.push_text(&mut text);
        text.push('\n');
        if let Some(store_key) = &self.store_key {
            text.push_str("store ");
            push_hex(&mut text, store_key.expose());
            text.push('\n');
        }
        for (label, key) in &self.label_keys {
            text.push_str("label ");
            text.push_str(label);
            text.push(' ');
            push_hex(&mut text, key.expose());
            text.push('\n');
        }
        text
    }

    /// Read a bundle. A file other users can read is refused, and so is anything not exactly the format.
    pub fn read(path: &Path) -> Result<Self, Error> {
        let mut file = open_checked(path)?;
        let len = file.metadata().map(|m| m.len()).map_err(|e| at(path, &e))?;
        let raw = read_secret_sized(&mut file, BUNDLE_MAX, len).map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => bad("the key bundle is too large to be one"),
            _ => at(path, &e),
        })?;
        let text = std::str::from_utf8(&raw).map_err(|_| bad("the key bundle is not text"))?;
        Self::parse(text)
    }

    /// The bundle in `text`: the format line, then the member, token, store key and label lines.
    fn parse(text: &str) -> Result<Self, Error> {
        let mut lines = text.lines();
        let keyless = keyless_format(lines.next())?;
        let mut fields = Fields::default();
        for line in lines {
            fields.take(line, keyless)?;
        }
        fields.finish(keyless)
    }

    /// The bundle as a key source: it answers for the store key and the label keys of the store named
    /// `store_name`, and for nothing else. It cannot be written to.
    pub fn into_source(self, store_name: &str) -> BundleKeys {
        BundleKeys {
            store_name: store_name.to_string(),
            store_key: self.store_key,
            label_keys: self.label_keys,
        }
    }
}

/// Open the bundle file once, never through a symbolic link and without blocking; judged on the descriptor, not the
/// path, so what is checked is what is read (#2252). A file that is not ours, not a regular file or readable by other
/// users is refused.
fn open_checked(path: &Path) -> Result<std::fs::File, Error> {
    let file = open_secret_file(path).map_err(|e| {
        if is_symlink_refusal(&e) {
            bad(format!(
                "{} is a symbolic link; a key bundle must be the file itself",
                shown_path(path)
            ))
        } else {
            at(path, &e)
        }
    })?;
    match fault_of(&file).map_err(|e| at(path, &e))? {
        Some(Fault::NotRegular) => {
            return Err(bad(format!("{} is not a regular file", shown_path(path))));
        }
        Some(Fault::NotOurs) => {
            return Err(bad(format!(
                "{} is not owned by the user running klatch",
                shown_path(path)
            )));
        }
        Some(Fault::Loose(mode)) => {
            return Err(bad(format!(
                "{} is readable by other users (mode {mode:o}); a key bundle must be chmod 600",
                shown_path(path)
            )));
        }
        None => {}
    }
    Ok(file)
}

/// A member name is 1 to 40 characters of letters, digits, dot, dash and underscore.
fn klatch_valid_member(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 40
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Whether the format line says keyless: format 1 carries the store key; format 2 (#2853) is keyless and refuses a
/// `store` line, so a keyless bundle cannot be turned into a keyed one by adding a line.
fn keyless_format(first: Option<&str>) -> Result<bool, Error> {
    match first {
        Some("klatch-bundle 1") => Ok(false),
        Some("klatch-bundle 2") => Ok(true),
        _ => Err(bad(
            "not a klatch key bundle of a version this klatch knows",
        )),
    }
}

/// The refusal of a line the format does not allow there.
fn refused() -> Error {
    bad("the key bundle has a line this klatch does not accept")
}

/// The lines of a bundle read so far.
#[derive(Default)]
struct Fields {
    member: Option<String>,
    token: Option<Token>,
    store: Option<Key>,
    labels: Vec<(String, Key)>,
}

impl Fields {
    /// Take one line after the format line, or refuse it.
    fn take(&mut self, line: &str, keyless: bool) -> Result<(), Error> {
        let parts: Vec<&str> = line.split(' ').collect();
        match parts.as_slice() {
            ["label", ..] if keyless => Err(bad(
                "a keyless bundle holds no label key: issue the credential again with `klatch worker issue --keyless`",
            )),
            ["member", m] => self.set_member(m),
            ["token", t] => self.set_token(t),
            ["store", k] => self.set_store(k, keyless),
            ["label", l, k] => self.add_label(l, k),
            _ => Err(refused()),
        }
    }

    fn set_member(&mut self, m: &str) -> Result<(), Error> {
        if self.member.is_some() || !klatch_valid_member(m) {
            return Err(refused());
        }
        self.member = Some(m.to_string());
        Ok(())
    }

    fn set_token(&mut self, t: &str) -> Result<(), Error> {
        if self.token.is_some() {
            return Err(refused());
        }
        self.token = Some(Token::parse(t).ok_or_else(|| bad("the bundle's token is malformed"))?);
        Ok(())
    }

    fn set_store(&mut self, k: &str, keyless: bool) -> Result<(), Error> {
        if self.store.is_some() || keyless {
            return Err(refused());
        }
        self.store = Some(unhex(k).ok_or_else(|| bad("the bundle's store key is malformed"))?);
        Ok(())
    }

    fn add_label(&mut self, l: &str, k: &str) -> Result<(), Error> {
        if self.labels.iter().any(|(n, _)| n == l) {
            return Err(refused());
        }
        let key = unhex(k).ok_or_else(|| bad("a label key in the bundle is malformed"))?;
        self.labels.push((l.to_string(), key));
        Ok(())
    }

    /// The bundle, once every line is read: a member and a token, and a store key exactly when the bundle is keyed.
    fn finish(self, keyless: bool) -> Result<Bundle, Error> {
        Ok(Bundle {
            member: self
                .member
                .ok_or_else(|| bad("the bundle names no member"))?,
            token: self.token.ok_or_else(|| bad("the bundle has no token"))?,
            store_key: match (self.store, keyless) {
                (Some(k), false) => Some(k),
                (None, true) => None,
                _ => return Err(bad("the bundle has no store key")),
            },
            label_keys: self.labels,
        })
    }
}

/// A read-only key source backed by a worker's bundle.
pub struct BundleKeys {
    store_name: String,
    store_key: Option<Key>,
    label_keys: Vec<(String, Key)>,
}

impl KeySource for BundleKeys {
    fn get(&self, name: &str) -> Result<Option<Key>, Error> {
        if name == self.store_name {
            return match &self.store_key {
                Some(k) => Ok(Some(Key::from_bytes(*k.expose()))),
                // never `None`: that reads as "a new store" to the opener, which must not make or find a key
                None => Err(Error::Bad(KEYLESS_REFUSAL.to_owned())),
            };
        }
        Ok(self
            .label_keys
            .iter()
            .find(|(label, _)| label_key_name(&self.store_name, label) == name)
            .map(|(_, k)| Key::from_bytes(*k.expose())))
    }
    fn put(&self, _name: &str, _key: &Key) -> Result<(), Error> {
        Err(Error::Store("a worker's key bundle is read-only".into()))
    }
    fn delete(&self, _name: &str) -> Result<(), Error> {
        Err(Error::Store("a worker's key bundle is read-only".into()))
    }
    fn describe(&self) -> &'static str {
        "key bundle"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    fn dir(tag: &str) -> crate::store::test_dir::TestDir {
        crate::store::test_dir::TestDir::new(&format!("bundle-{tag}"))
    }

    fn sample() -> Bundle {
        Bundle {
            member: "w-1".into(),
            token: Token::generate().unwrap(),
            store_key: Some(Key::from_bytes([1; 32])),
            label_keys: vec![("private".into(), Key::from_bytes([2; 32]))],
        }
    }

    #[test]
    fn a_failed_fill_removes_the_file_this_call_created() {
        let d = dir("failfill");
        let p = d.join("b");
        let r = create_and_fill(&p, |f| {
            f.write_all(b"klatch-bundle 1\nstore partial")?;
            Err(std::io::Error::other("disk full"))
        });
        assert!(r.is_err());
        assert!(!p.exists(), "the partial bundle was left on disk");
    }

    #[test]
    fn a_failed_create_leaves_an_existing_file_alone() {
        let d = dir("existing");
        let p = d.join("b");
        std::fs::write(&p, b"mine").unwrap();
        let r = create_and_fill(&p, |_| panic!("must not fill a file it did not create"));
        assert!(r.is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"mine");
        assert!(sample().write(&p).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"mine");
    }

    #[test]
    fn key_text_with_a_sign_or_a_non_hex_digit_is_not_a_key() {
        // `u8::from_str_radix("+f", 16)` is Ok(15): `+f` repeated used to parse as a key (#2371)
        assert!(unhex(&"+f".repeat(KEY_LEN)).is_none());
        assert!(unhex(&"-f".repeat(KEY_LEN)).is_none());
        assert!(unhex(&" f".repeat(KEY_LEN)).is_none());
        assert!(unhex(&"0x".repeat(KEY_LEN)).is_none());
        assert!(unhex(&format!("{}\u{ff10}", "f".repeat(KEY_LEN * 2 - 3))).is_none());
        assert!(unhex(&"0f".repeat(KEY_LEN)).is_some());
        assert!(unhex(&"Ab".repeat(KEY_LEN)).is_some());
    }

    #[test]
    fn a_bundle_with_plus_signed_key_text_is_refused() {
        let d = dir("plus");
        let p = d.join("b");
        sample().write(&p).unwrap();
        let good = std::fs::read_to_string(&p).unwrap();
        for (i, from) in [
            format!("store {}", "01".repeat(32)),
            format!("label private {}", "02".repeat(32)),
        ]
        .iter()
        .enumerate()
        {
            let to = from
                .replace(&"01".repeat(32), &"+1".repeat(32))
                .replace(&"02".repeat(32), &"+2".repeat(32));
            let q = d.join(format!("c{i}"));
            std::fs::write(&q, good.replace(from, &to)).unwrap();
            std::fs::set_permissions(&q, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert!(Bundle::read(&q).is_err(), "case {i} was accepted");
        }
    }

    #[test]
    fn a_token_round_trips_hashes_and_matches_only_itself_in_constant_time() {
        let (a, b) = (Token::generate().unwrap(), Token::generate().unwrap());
        let text = a.to_text();
        assert!(text.starts_with("KLATCH-CRED-"));
        let back = Token::parse(&text).unwrap();
        assert_eq!(back.hash(), a.hash());
        assert!(a.matches(&a.hash()) && !a.matches(&b.hash()));
        assert!(!a.matches(&[0u8; 5]), "a short hash must not match");
        assert_ne!(
            a.hash().to_vec(),
            a.to_text().as_bytes().to_vec(),
            "the stored value is a hash, not the token"
        );
        assert_eq!(format!("{a:?}"), "Token(<redacted>)");
    }

    #[test]
    fn something_that_is_not_a_token_is_refused() {
        for bad in [
            "",
            "KLATCH-CRED-",
            "KLATCH-CRED-AAAA",
            "KLATCH-AAAA",
            "hello",
            "KLATCH-CRED-!!!!",
        ] {
            assert!(Token::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_bundle_round_trips_through_a_file_that_only_its_owner_can_read() {
        let d = dir("rt");
        let p = d.join("w-1.bundle");
        let b = sample();
        b.write(&p).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().mode() & 0o777, 0o600);
        let back = Bundle::read(&p).unwrap();
        assert_eq!(back.member, "w-1");
        assert_eq!(back.token.hash(), b.token.hash());
        assert_eq!(back.store_key, b.store_key);
        assert_eq!(back.label_keys.len(), 1);
        assert_eq!(back.label_keys[0].1, Key::from_bytes([2; 32]));
    }

    #[test]
    fn writing_never_replaces_a_file_and_reading_refuses_a_file_others_can_read() {
        let d = dir("perm");
        let p = d.join("b");
        sample().write(&p).unwrap();
        assert!(sample().write(&p).is_err(), "a bundle replaced a file");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();
        let err = Bundle::read(&p)
            .err()
            .expect("read a loose bundle")
            .to_string();
        assert!(err.contains("chmod 600"), "{err}");
    }

    #[test]
    fn a_malformed_bundle_is_refused_whole_and_its_error_never_prints_a_key() {
        let d = dir("bad");
        let good = {
            let p = d.join("good");
            sample().write(&p).unwrap();
            std::fs::read_to_string(&p).unwrap()
        };
        let cases = [
            good.replace("klatch-bundle 1", "klatch-bundle 2"),
            good.replace("member w-1", "member bad name"),
            format!("{good}extra line\n"),
            format!("{good}member w-2\n"),
            good.lines()
                .filter(|l| !l.starts_with("store"))
                .collect::<Vec<_>>()
                .join("\n"),
            good.replace("store 01", "store zz"),
            format!("{good}label private {}\n", "03".repeat(32)),
        ];
        for (i, text) in cases.iter().enumerate() {
            let p = d.join(format!("case{i}"));
            std::fs::write(&p, text).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
            let err = Bundle::read(&p)
                .err()
                .unwrap_or_else(|| panic!("case {i} was accepted"))
                .to_string();
            assert!(
                !err.contains("0101") && !err.contains("0202"),
                "case {i}: {err}"
            );
        }
    }

    fn read_text(d: &std::path::Path, tag: &str, text: &str) -> Result<Bundle, Error> {
        let p = d.join(tag);
        std::fs::write(&p, text).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        Bundle::read(&p)
    }

    #[test]
    fn a_bundle_member_that_is_empty_too_long_or_has_a_slash_is_refused() {
        let d = dir("member");
        let good = {
            let p = d.join("good");
            sample().write(&p).unwrap();
            std::fs::read_to_string(&p).unwrap()
        };
        let long40 = "a".repeat(40);
        let ok = read_text(
            &d,
            "ok40",
            &good.replace("member w-1", &format!("member {long40}")),
        )
        .expect("40 characters is the longest allowed member");
        assert_eq!(ok.member, long40);
        for (tag, name) in [
            ("empty", String::new()),
            ("long41", "a".repeat(41)),
            ("slash", "a/b".to_string()),
            ("dotdot", "../x".to_string()),
            ("symbol", "a@b".to_string()),
            ("unicode", "w\u{e9}".to_string()),
        ] {
            let text = good.replace("member w-1", &format!("member {name}"));
            assert!(
                read_text(&d, tag, &text).is_err(),
                "a member named {name:?} was accepted"
            );
        }
        for name in ["a.b", "a_b", "a-b", "A1"] {
            let text = good.replace("member w-1", &format!("member {name}"));
            assert_eq!(read_text(&d, "legal", &text).unwrap().member, name);
        }
    }

    #[test]
    fn a_bundle_with_two_token_lines_is_refused_and_the_first_one_is_never_replaced() {
        let d = dir("twotokens");
        let p = d.join("good");
        sample().write(&p).unwrap();
        let good = std::fs::read_to_string(&p).unwrap();
        let other = Token::generate().unwrap();
        let twice = format!("{good}token {}\n", other.to_text().as_str());
        assert!(
            read_text(&d, "twice", &twice).is_err(),
            "a second token line was accepted"
        );
    }

    /// #723: a second `store` line must not replace the first, as a second `token` or `member` line must not.
    #[test]
    fn a_bundle_with_two_store_lines_is_refused_and_the_first_one_is_never_replaced() {
        let d = dir("twostores");
        let p = d.join("good");
        sample().write(&p).unwrap();
        let good = std::fs::read_to_string(&p).unwrap();
        let twice = format!("{good}store {}\n", "03".repeat(32));
        assert!(
            read_text(&d, "twice", &twice).is_err(),
            "a second store line was accepted"
        );
        assert_eq!(
            read_text(&d, "once", &good).unwrap().store_key,
            Some(Key::from_bytes([1; 32]))
        );
    }

    fn keyless() -> Bundle {
        Bundle {
            store_key: None,
            label_keys: vec![],
            ..sample()
        }
    }

    #[test]
    fn a_keyless_bundle_is_format_2_has_no_store_line_and_reads_back() {
        let d = dir("keyless");
        let p = d.join("k");
        keyless().write(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("klatch-bundle 2\n"), "{text}");
        assert!(
            !text.contains("store "),
            "the keyless bundle has a store line"
        );
        let back = Bundle::read(&p).unwrap();
        assert!(back.store_key.is_none());
        assert_eq!(back.member, "w-1");
        assert!(back.label_keys.is_empty());
    }

    #[test]
    fn a_keyless_bundle_with_a_store_line_and_a_keyed_one_without_are_refused() {
        let d = dir("keyless-mix");
        let p = d.join("k");
        keyless().write(&p).unwrap();
        let k = std::fs::read_to_string(&p).unwrap();
        let with = format!("{k}store {}\n", "01".repeat(32));
        assert!(
            read_text(&d, "with", &with).is_err(),
            "a store line was accepted in format 2"
        );
        let without = k.replace("klatch-bundle 2", "klatch-bundle 1");
        assert!(
            read_text(&d, "without", &without).is_err(),
            "format 1 read without a store key"
        );
    }

    #[test]
    fn a_keyless_key_source_refuses_the_store_key_and_holds_no_label_key() {
        let src = keyless().into_source("store-abc");
        let e = src.get("store-abc").unwrap_err().to_string();
        assert!(e.contains("no store key") && e.contains("gateway"), "{e}");
        assert!(src.get("store-abc.label.private").unwrap().is_none());
    }

    #[test]
    fn a_keyless_bundle_with_a_label_key_is_refused_and_says_to_issue_again() {
        let d = dir("keyless-label");
        let p = d.join("k");
        keyless().write(&p).unwrap();
        let k = std::fs::read_to_string(&p).unwrap();
        let with = format!("{k}label private {}\n", "02".repeat(32));
        let e = read_text(&d, "with", &with)
            .err()
            .expect("a label key was accepted in format 2")
            .to_string();
        assert!(e.contains("label key") && e.contains("issue"), "{e}");
        assert!(!e.contains("0202") && !e.contains("private"), "{e}");
    }

    #[test]
    fn as_a_key_source_it_answers_for_its_own_keys_only_and_cannot_be_written() {
        let src = sample().into_source("store-abc");
        assert_eq!(
            src.get("store-abc").unwrap().unwrap(),
            Key::from_bytes([1; 32])
        );
        assert_eq!(
            src.get("store-abc.label.private").unwrap().unwrap(),
            Key::from_bytes([2; 32])
        );
        assert!(src.get("store-abc.label.secret").unwrap().is_none());
        assert!(src.get("store-other").unwrap().is_none());
        assert!(src.put("store-abc", &Key::from_bytes([9; 32])).is_err());
        assert!(src.delete("store-abc").is_err());
    }

    #[test]
    fn a_bundle_that_is_a_symbolic_link_is_refused_even_when_it_points_at_a_good_bundle() {
        let d = dir("symlink");
        let real = d.join("real");
        sample().write(&real).unwrap();
        let link = d.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = Bundle::read(&link)
            .err()
            .expect("a link was read")
            .to_string();
        assert!(err.contains("must be the file itself"), "{err}");
        // the file itself still reads
        assert!(Bundle::read(&real).is_ok());
    }

    #[test]
    fn a_dangling_link_in_place_of_a_bundle_says_link_not_missing() {
        let d = dir("dangling");
        let link = d.join("link");
        std::os::unix::fs::symlink(d.join("nowhere"), &link).unwrap();
        let err = Bundle::read(&link).err().expect("read").to_string();
        assert!(err.contains("must be the file itself"), "{err}");
    }

    /// #2322: the buffer is reserved once, term by term. A reservation that is too small grows the `String` and leaves
    /// an unwiped copy of the first secrets behind (#2248), so the spare room is the same whatever the bundle holds.
    #[test]
    fn the_bundle_text_is_written_into_a_buffer_that_never_grows() {
        const SPARE: usize = 34;
        for (member, labels) in [(1, 0), (3, 1), (40, 1), (1, 9), (40, 200)] {
            let mut b = sample();
            b.member = "m".repeat(member);
            b.label_keys = (0..labels)
                .map(|i| (format!("label-{i}"), Key::from_bytes([3; 32])))
                .collect();
            let text = b.text();
            assert_eq!(
                text.capacity() - text.len(),
                SPARE,
                "member {member}, {labels} labels"
            );
        }
    }

    #[test]
    fn a_file_too_large_to_be_a_bundle_is_refused_as_that() {
        let d = dir("toolarge");
        let err = read_text(&d, "big", &"x".repeat(BUNDLE_MAX + 1))
            .err()
            .expect("an oversized bundle was read");
        assert!(
            matches!(&err, Error::Bad(m) if m == "the key bundle is too large to be one"),
            "{err}"
        );
    }

    #[test]
    fn a_bundle_source_names_itself_for_messages() {
        assert_eq!(sample().into_source("store-abc").describe(), "key bundle");
    }

    #[test]
    fn a_fifo_in_place_of_a_bundle_is_refused_and_never_blocks() {
        use std::os::unix::ffi::OsStrExt;
        let d = dir("fifo");
        let path = d.join("fifo");
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Bundle::read(&path).err().map(|e| e.to_string()));
        });
        let err = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the read did not return: it blocked")
            .expect("a fifo was read");
        assert!(err.contains("not a regular file"), "{err}");
    }
}

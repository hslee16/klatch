use crate::keys::{Key, recovery_code};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug)]
pub enum Error {
    /// The keystore could not be reached or refused (the text says why, never a key).
    Store(String),
    /// The keystore is there but locked, or has no login collection, so it cannot say whether a key exists. This is
    /// never "no key": a caller that read it as missing could make a new key and orphan the store (#561).
    Locked(String),
    /// A stored value is not a key (wrong length, or a file readable by others).
    Bad(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(m) => write!(f, "key store: {m}"),
            Self::Locked(m) => write!(f, "key store: {m}"),
            Self::Bad(m) => write!(f, "key store: {m}"),
        }
    }
}
impl std::error::Error for Error {}

/// Where named keys are kept. One interface for every backend: create or replace, fetch, remove.
pub trait KeySource {
    /// The key named `name`, or `None` when there is none.
    fn get(&self, name: &str) -> Result<Option<Key>, Error>;
    /// Store `key` as `name`, replacing any earlier one (this is how a key is rotated).
    fn put(&self, name: &str, key: &Key) -> Result<(), Error>;
    /// Remove the key named `name` (revoke it). Removing a missing key is not an error.
    fn delete(&self, name: &str) -> Result<(), Error>;
    /// A short name for this backend, for messages (`keychain`, `file`, ...).
    fn describe(&self) -> &'static str;
    /// A directory of plain files kept beside the keys, where the store's generation is recorded (#2868); `None` for
    /// a source that has no such directory (a worker's key bundle), where the check is left off.
    fn counter_dir(&self) -> Option<&std::path::Path> {
        None
    }
    /// Remove a copy of the key `name` that an older install left in another keystore, after the key was replaced
    /// (rotated): the old key must not stay readable there (#2250). A source with no older keystore has nothing to
    /// remove, which is the default. Removing a copy that is not there is not an error.
    fn retire_older_copies(&self, _name: &str) -> Result<(), Error> {
        Ok(())
    }
    /// Where `retire_older_copies` looks, as a fixed phrase for the message said when it fails (#2734): the login
    /// Keychain on macOS, the key file on Linux next to the Secret Service. Never a path or a caller value.
    fn older_copy_place(&self) -> &'static str {
        "older keystore"
    }
}

/// The most characters a key name may have.
pub const MAX_KEY_NAME_LEN: usize = 64;

/// Names are used as file names and keystore labels, so they stay in a small alphabet.
pub(crate) fn check_name(name: &str) -> Result<(), Error> {
    let ok = !name.is_empty()
        && name.len() <= MAX_KEY_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(Error::Bad(format!(
            "bad key name \"{}\"",
            crate::domain::shown(name)
        )))
    }
}

/// An in-memory source, for tests.
#[derive(Default)]
pub struct MemoryKeys(RefCell<HashMap<String, [u8; crate::keys::KEY_LEN]>>);

impl KeySource for MemoryKeys {
    fn get(&self, name: &str) -> Result<Option<Key>, Error> {
        check_name(name)?;
        Ok(self.0.borrow().get(name).map(|b| Key::from_bytes(*b)))
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), Error> {
        check_name(name)?;
        self.0.borrow_mut().insert(name.to_string(), *key.expose());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), Error> {
        check_name(name)?;
        self.0.borrow_mut().remove(name);
        Ok(())
    }
    fn describe(&self) -> &'static str {
        "memory"
    }
}

/// Keys live in a file readable only by you; a key found only in `legacy` (the keystore of an older install) is
/// copied into the file the first time it is read. A rebuilt unsigned program is a stranger to the macOS Keychain
/// and would make it ask for a password (#480), so new keys never go there; the file is the same protection
/// against other users and stolen disks. Signed releases may use the Keychain again (#371, #424).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct FileFirst {
    file: crate::keys::FileKeys,
    legacy: Box<dyn KeySource>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl FileFirst {
    pub fn new(file: crate::keys::FileKeys, legacy: Box<dyn KeySource>) -> Self {
        Self { file, legacy }
    }
}

impl KeySource for FileFirst {
    fn counter_dir(&self) -> Option<&std::path::Path> {
        self.file.counter_dir()
    }
    fn get(&self, name: &str) -> Result<Option<Key>, Error> {
        if let Some(key) = self.file.get(name)? {
            return Ok(Some(key));
        }
        let Some(key) = self.legacy.get(name)? else {
            return Ok(None);
        };
        self.file.put(name, &key)?;
        Ok(Some(key))
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), Error> {
        self.file.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), Error> {
        self.file.delete(name)?;
        // an older keystore copy must not outlive a revoked key, but a stuck keystore must not block the revoke
        let _ = self.legacy.delete(name);
        Ok(())
    }
    fn describe(&self) -> &'static str {
        "key file"
    }
    fn retire_older_copies(&self, name: &str) -> Result<(), Error> {
        // `put` writes only the file, so an install that predates it still has the old key in the older keystore, and
        // `get` would copy it back into the file if the file were ever missing (#2250)
        self.legacy.delete(name)
    }
    fn older_copy_place(&self) -> &'static str {
        "login Keychain"
    }
}

/// A keystore with a second place a key may also live (Linux: the Secret Service, and the key file that a session
/// without a bus uses, #2369). One store is used from both kinds of session, so a key the primary lacks is looked
/// for in the other before it is called missing, a new key goes only to the primary, and a rotation or a revoke
/// removes the other copy so a revoked key stays readable nowhere. A key found in the other is not copied.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct WithOther {
    primary: Box<dyn KeySource>,
    other: Box<dyn KeySource>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl WithOther {
    pub fn new(primary: Box<dyn KeySource>, other: Box<dyn KeySource>) -> Self {
        Self { primary, other }
    }
}

impl KeySource for WithOther {
    fn counter_dir(&self) -> Option<&std::path::Path> {
        self.other.counter_dir()
    }
    fn get(&self, name: &str) -> Result<Option<Key>, Error> {
        // a locked or failing primary is an error, never "missing", so the other is asked only after a plain miss
        match self.primary.get(name)? {
            Some(key) => Ok(Some(key)),
            None => self.other.get(name),
        }
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), Error> {
        self.primary.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), Error> {
        self.primary.delete(name)?;
        // a copy in the other place must not outlive a revoked key, but a stuck one must not block the revoke
        let _ = self.other.delete(name);
        Ok(())
    }
    fn describe(&self) -> &'static str {
        self.primary.describe()
    }
    fn retire_older_copies(&self, name: &str) -> Result<(), Error> {
        // `put` writes only the primary, so the other place may still hold the old key, and a later `get` from a
        // session that reaches only the other would find it
        self.other.delete(name)
    }
    fn older_copy_place(&self) -> &'static str {
        self.other.older_copy_place()
    }
}

/// Make a new key named `name`, store it, and return it with its recovery code. Replaces an existing key: rotate
/// by calling this and then re-encrypting under the new key.
pub fn create(
    source: &dyn KeySource,
    name: &str,
) -> Result<(Key, zeroize::Zeroizing<String>), Error> {
    let key = Key::generate().map_err(|e| Error::Store(format!("no random source: {e}")))?;
    source.put(name, &key)?;
    let code = recovery_code(&key);
    Ok((key, code))
}

/// The key named `name`; if there is none, make one. The recovery code is returned only when a key was made, so a
/// caller can show it exactly once.
pub fn open_or_create(
    source: &dyn KeySource,
    name: &str,
) -> Result<(Key, Option<zeroize::Zeroizing<String>>), Error> {
    match source.get(name)? {
        Some(key) => Ok((key, None)),
        None => create(source, name).map(|(k, c)| (k, Some(c))),
    }
}

/// The name of the key for the store in `home`: one key per store, so two stores on one machine never share a key.
pub fn store_key_name(home: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let canonical = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let d = Sha256::digest(canonical.to_string_lossy().as_bytes());
    let hex: String = d.iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("store-{hex}")
}

/// The source this machine uses by default: the keystore of the operating system when there is one, else a 0600
/// file under `dir`. `Ok` carries a warning when the file had to stand in for a keystore. `name` is the key the
/// caller is about to read: the Linux keyring is asked for it once, to find out whether it answers and to read it
/// (#562).
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
pub fn default_source(dir: &std::path::Path, name: &str) -> (Box<dyn KeySource>, Option<String>) {
    #[cfg(target_os = "macos")]
    {
        (
            Box::new(FileFirst::new(
                crate::keys::FileKeys::new(dir),
                Box::new(crate::keys::Keychain::new("klatch")),
            )),
            None,
        )
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(s) = crate::keys::linux::SecretService::detect(name) {
            // the same store may be used from a session without a bus, which keeps its key in the file (#2369)
            return (
                Box::new(WithOther::new(
                    Box::new(s),
                    Box::new(crate::keys::FileKeys::new(dir)),
                )),
                None,
            );
        }
        (
            Box::new(crate::keys::FileKeys::new(dir)),
            Some("no secret service found: the key is kept in a file readable only by you; anyone who can read your files as you can read it".into()),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        (
            Box::new(crate::keys::FileKeys::new(dir)),
            Some("no keystore backend for this system yet: the key is kept in a file readable only by you".into()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_first_copies_an_older_keystore_key_into_the_file_once() {
        let dir = crate::store::test_dir::TestDir::new("ff");
        let legacy = MemoryKeys::default();
        let key = Key::from_bytes([9; 32]);
        legacy.put("store", &key).unwrap();
        let src = FileFirst::new(crate::keys::FileKeys::new(&dir), Box::new(legacy));
        assert_eq!(src.get("store").unwrap().unwrap(), key);
        // the file now holds it, so a keystore that is gone or stuck is not asked again
        let only_file = crate::keys::FileKeys::new(&dir);
        assert_eq!(only_file.get("store").unwrap().unwrap(), key);
    }

    /// A keystore that must never be asked: a read of the macOS Keychain by a binary it does not know is the one
    /// slow, prompting call in key custody (#372), so a key the file already holds must never reach it.
    struct NeverAsked;

    impl KeySource for NeverAsked {
        fn get(&self, _name: &str) -> Result<Option<Key>, Error> {
            panic!("the older keystore was asked although the key file holds the key");
        }
        fn put(&self, _name: &str, _key: &Key) -> Result<(), Error> {
            panic!("the older keystore was written");
        }
        fn delete(&self, _name: &str) -> Result<(), Error> {
            Ok(())
        }
        fn describe(&self) -> &'static str {
            "never asked"
        }
    }

    #[test]
    fn file_first_never_asks_the_older_keystore_for_a_key_the_file_holds() {
        let dir = crate::store::test_dir::TestDir::new("ff3");
        let file = crate::keys::FileKeys::new(&dir);
        let key = Key::from_bytes([4; 32]);
        file.put("store", &key).unwrap();
        let src = FileFirst::new(file, Box::new(NeverAsked));
        assert_eq!(src.get("store").unwrap().unwrap(), key);
        assert_eq!(src.get("store").unwrap().unwrap(), key);
    }

    #[test]
    fn file_first_writes_new_keys_to_the_file_not_the_keystore() {
        let dir = crate::store::test_dir::TestDir::new("ff2");
        let src = FileFirst::new(
            crate::keys::FileKeys::new(&dir),
            Box::new(MemoryKeys::default()),
        );
        let (key, _) = create(&src, "store").unwrap();
        assert_eq!(
            crate::keys::FileKeys::new(&dir)
                .get("store")
                .unwrap()
                .unwrap(),
            key
        );
        src.delete("store").unwrap();
        assert!(src.get("store").unwrap().is_none());
    }

    #[test]
    fn retiring_older_copies_removes_the_older_keystore_item_and_a_missing_one_is_fine() {
        let dir = crate::store::test_dir::TestDir::new("ff-retire");
        let older = std::rc::Rc::new(MemoryKeys::default());
        struct Shared(std::rc::Rc<MemoryKeys>);
        impl KeySource for Shared {
            fn get(&self, n: &str) -> Result<Option<Key>, Error> {
                self.0.get(n)
            }
            fn put(&self, n: &str, k: &Key) -> Result<(), Error> {
                self.0.put(n, k)
            }
            fn delete(&self, n: &str) -> Result<(), Error> {
                self.0.delete(n)
            }
            fn describe(&self) -> &'static str {
                "shared"
            }
        }
        older.put("store", &Key::from_bytes([5; 32])).unwrap();
        older.put("other", &Key::from_bytes([6; 32])).unwrap();
        let src = FileFirst::new(
            crate::keys::FileKeys::new(&dir),
            Box::new(Shared(older.clone())),
        );
        src.retire_older_copies("store").unwrap();
        assert!(older.get("store").unwrap().is_none());
        assert!(
            older.get("other").unwrap().is_some(),
            "another key was removed"
        );
        src.retire_older_copies("store").unwrap();
        // a source with no older keystore has nothing to remove
        crate::keys::FileKeys::new(&dir)
            .retire_older_copies("store")
            .unwrap();
        MemoryKeys::default().retire_older_copies("store").unwrap();
    }

    #[test]
    fn a_failure_to_retire_an_older_copy_is_reported_to_the_caller() {
        let dir = crate::store::test_dir::TestDir::new("ff-retire-fail");
        struct Stuck;
        impl KeySource for Stuck {
            fn get(&self, _: &str) -> Result<Option<Key>, Error> {
                Ok(None)
            }
            fn put(&self, _: &str, _: &Key) -> Result<(), Error> {
                Ok(())
            }
            fn delete(&self, _: &str) -> Result<(), Error> {
                Err(Error::Store("keychain: timed out".into()))
            }
            fn describe(&self) -> &'static str {
                "stuck"
            }
        }
        let src = FileFirst::new(crate::keys::FileKeys::new(&dir), Box::new(Stuck));
        assert!(matches!(
            src.retire_older_copies("store"),
            Err(Error::Store(_))
        ));
    }

    #[test]
    fn the_memory_and_file_first_sources_name_themselves_for_messages() {
        let dir = crate::store::test_dir::TestDir::new("ff-describe");
        let src = FileFirst::new(crate::keys::FileKeys::new(&dir), Box::new(NeverAsked));
        assert_eq!(src.describe(), "key file");
        assert_eq!(MemoryKeys::default().describe(), "memory");
    }

    #[test]
    fn create_stores_a_key_and_returns_its_recovery_code() {
        let src = MemoryKeys::default();
        let (key, code) = create(&src, "store").unwrap();
        assert_eq!(src.get("store").unwrap().unwrap(), key);
        assert_eq!(crate::keys::restore(&code).unwrap(), key);
    }

    #[test]
    fn open_or_create_shows_the_code_only_the_first_time() {
        let src = MemoryKeys::default();
        let (a, first) = open_or_create(&src, "store").unwrap();
        let (b, second) = open_or_create(&src, "store").unwrap();
        assert!(first.is_some() && second.is_none());
        assert_eq!(a, b);
    }

    /// A keystore that is locked: it cannot say whether a key exists, and it records any key put into it.
    struct LockedKeys(std::cell::Cell<bool>);

    impl KeySource for LockedKeys {
        fn get(&self, _name: &str) -> Result<Option<Key>, Error> {
            Err(Error::Locked("the keyring is locked".into()))
        }
        fn put(&self, _name: &str, _key: &Key) -> Result<(), Error> {
            self.0.set(true);
            Ok(())
        }
        fn delete(&self, _name: &str) -> Result<(), Error> {
            Ok(())
        }
        fn describe(&self) -> &'static str {
            "locked"
        }
    }

    #[test]
    fn a_locked_keystore_never_leads_to_a_new_key_being_made() {
        let src = LockedKeys(std::cell::Cell::new(false));
        assert!(matches!(
            open_or_create(&src, "store"),
            Err(Error::Locked(_))
        ));
        assert!(!src.0.get(), "a key was made while the keystore was locked");
    }

    #[test]
    fn each_store_directory_has_its_own_key_name_and_the_name_is_safe() {
        let a = store_key_name(std::path::Path::new("/tmp/klatch-a"));
        let b = store_key_name(std::path::Path::new("/tmp/klatch-b"));
        assert_ne!(a, b);
        assert_eq!(a, store_key_name(std::path::Path::new("/tmp/klatch-a")));
        assert!(check_name(&a).is_ok(), "{a}");
    }

    #[test]
    fn rotating_replaces_the_key_and_revoking_removes_it() {
        let src = MemoryKeys::default();
        let (old, _) = create(&src, "store").unwrap();
        let (new, _) = create(&src, "store").unwrap();
        assert_ne!(old, new);
        assert_eq!(src.get("store").unwrap().unwrap(), new);
        src.delete("store").unwrap();
        assert!(src.get("store").unwrap().is_none());
        src.delete("store").unwrap();
    }

    #[test]
    fn a_refused_name_is_shown_capped_and_ascii() {
        let hostile = format!("\u{1b}[31m\u{202e}\u{e0041}\n{}", "n".repeat(100 * 1024));
        let e = MemoryKeys::default().get(&hostile).unwrap_err();
        let Error::Bad(text) = e else {
            panic!("not Bad")
        };
        assert!(
            text.is_ascii() && !text.chars().any(char::is_control),
            "{text:?}"
        );
        assert!(text.len() < 200, "{}", text.len());
        let plain = MemoryKeys::default().get("a b").unwrap_err();
        assert!(matches!(plain, Error::Bad(t) if t == "bad key name \"a b\""));
    }

    #[test]
    fn a_name_outside_the_safe_alphabet_is_refused_by_every_call() {
        let src = MemoryKeys::default();
        let k = Key::from_bytes([1; 32]);
        for bad in ["", "a b", "../x", "a/b", "x\n", &"n".repeat(65)] {
            assert!(
                src.get(bad).is_err() && src.put(bad, &k).is_err() && src.delete(bad).is_err(),
                "{bad:?}"
            );
        }
    }

    /// A handle on a keystore a test keeps, so it can look inside what a `WithOther` was given.
    struct Shared(std::rc::Rc<MemoryKeys>);
    impl KeySource for Shared {
        fn get(&self, n: &str) -> Result<Option<Key>, Error> {
            self.0.get(n)
        }
        fn put(&self, n: &str, k: &Key) -> Result<(), Error> {
            self.0.put(n, k)
        }
        fn delete(&self, n: &str) -> Result<(), Error> {
            self.0.delete(n)
        }
        fn describe(&self) -> &'static str {
            "shared"
        }
    }

    fn pair() -> (WithOther, std::rc::Rc<MemoryKeys>, std::rc::Rc<MemoryKeys>) {
        let a = std::rc::Rc::new(MemoryKeys::default());
        let b = std::rc::Rc::new(MemoryKeys::default());
        let src = WithOther::new(Box::new(Shared(a.clone())), Box::new(Shared(b.clone())));
        (src, a, b)
    }

    #[test]
    fn with_other_finds_a_key_that_only_the_other_source_holds() {
        let (src, _primary, other) = pair();
        let key = Key::from_bytes([7; 32]);
        other.put("store", &key).unwrap();
        assert_eq!(src.get("store").unwrap().unwrap(), key);
    }

    #[test]
    fn with_other_prefers_the_primary_and_never_asks_the_other_then() {
        let key = Key::from_bytes([8; 32]);
        let primary = MemoryKeys::default();
        primary.put("store", &key).unwrap();
        let src = WithOther::new(Box::new(primary), Box::new(NeverAsked));
        assert_eq!(src.get("store").unwrap().unwrap(), key);
    }

    #[test]
    fn with_other_is_missing_only_when_neither_source_has_the_key() {
        let (src, _a, _b) = pair();
        assert!(src.get("store").unwrap().is_none());
    }

    #[test]
    fn with_other_does_not_copy_a_found_key_into_the_primary() {
        let (src, primary, other) = pair();
        other.put("store", &Key::from_bytes([7; 32])).unwrap();
        src.get("store").unwrap().unwrap();
        assert!(primary.get("store").unwrap().is_none());
    }

    #[test]
    fn with_other_writes_only_the_primary() {
        let (src, primary, other) = pair();
        let key = Key::from_bytes([3; 32]);
        src.put("store", &key).unwrap();
        assert_eq!(primary.get("store").unwrap().unwrap(), key);
        assert!(other.get("store").unwrap().is_none());
    }

    #[test]
    fn with_other_rotation_retires_the_old_key_in_the_other_source() {
        let (src, primary, other) = pair();
        let old = Key::from_bytes([1; 32]);
        let new = Key::from_bytes([2; 32]);
        primary.put("store", &old).unwrap();
        other.put("store", &old).unwrap();
        other.put("elsewhere", &old).unwrap();
        src.put("store", &new).unwrap();
        src.retire_older_copies("store").unwrap();
        assert!(other.get("store").unwrap().is_none());
        assert!(other.get("elsewhere").unwrap().is_some());
        assert_eq!(src.get("store").unwrap().unwrap(), new);
    }

    #[test]
    fn with_other_retire_failure_is_reported_to_the_caller() {
        let src = WithOther::new(Box::new(MemoryKeys::default()), Box::new(StuckDelete));
        assert!(matches!(
            src.retire_older_copies("store"),
            Err(Error::Store(_))
        ));
    }

    #[test]
    fn with_other_delete_removes_both_copies_and_a_stuck_other_does_not_block_it() {
        let (src, primary, other) = pair();
        let key = Key::from_bytes([4; 32]);
        primary.put("store", &key).unwrap();
        other.put("store", &key).unwrap();
        src.delete("store").unwrap();
        assert!(primary.get("store").unwrap().is_none());
        assert!(other.get("store").unwrap().is_none());
        let a = std::rc::Rc::new(MemoryKeys::default());
        a.put("store", &key).unwrap();
        let src = WithOther::new(Box::new(Shared(a.clone())), Box::new(StuckDelete));
        src.delete("store").unwrap();
        assert!(a.get("store").unwrap().is_none());
    }

    #[test]
    fn with_other_a_locked_primary_is_never_read_as_missing() {
        let other = MemoryKeys::default();
        other.put("store", &Key::from_bytes([5; 32])).unwrap();
        let src = WithOther::new(
            Box::new(LockedKeys(std::cell::Cell::new(false))),
            Box::new(other),
        );
        assert!(matches!(src.get("store"), Err(Error::Locked(_))));
    }

    #[test]
    fn with_other_a_failing_other_source_is_not_read_as_missing() {
        let src = WithOther::new(Box::new(MemoryKeys::default()), Box::new(StuckDelete));
        assert!(matches!(src.get("store"), Err(Error::Store(_))));
    }

    #[test]
    fn with_other_names_itself_as_the_primary() {
        let (src, _a, _b) = pair();
        assert_eq!(src.describe(), "shared");
    }

    /// A source whose every call fails like a stuck keystore.
    struct StuckDelete;
    impl KeySource for StuckDelete {
        fn get(&self, _: &str) -> Result<Option<Key>, Error> {
            Err(Error::Store("stuck".into()))
        }
        fn put(&self, _: &str, _: &Key) -> Result<(), Error> {
            Err(Error::Store("stuck".into()))
        }
        fn delete(&self, _: &str) -> Result<(), Error> {
            Err(Error::Store("stuck".into()))
        }
        fn describe(&self) -> &'static str {
            "stuck"
        }
    }

    /// #2917: the fixed phrases of `older_copy_place`, said when an older copy cannot be removed (#2734).
    #[test]
    fn the_older_copy_place_is_a_fixed_phrase_for_each_source() {
        // the trait's default, as a source with no older keystore has it
        assert_eq!(MemoryKeys::default().older_copy_place(), "older keystore");
        let dir = crate::store::test_dir::TestDir::new("older-place");
        let file = || crate::keys::FileKeys::new(&dir);
        assert_eq!(file().older_copy_place(), "key file");
        let mac = FileFirst::new(file(), Box::new(MemoryKeys::default()));
        assert_eq!(mac.older_copy_place(), "login Keychain");
        let linux = WithOther::new(Box::new(MemoryKeys::default()), Box::new(file()));
        assert_eq!(linux.older_copy_place(), "key file");
    }
}

//! The keys of the labels a principal holds (DESIGN section 32 item 8): one independent random key per sealed label,
//! kept in the keystore under its own name, so holding the store key does not give a label's content.

use crate::keys::{Error, Key, KeySource};
use std::collections::HashMap;

fn is_key_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// The most characters a label may have and still be sealed: its key is named `store-<12 hex>.label.<label>`, and the
/// name a rotation keeps the new key under adds `-next`, and a key name may be 64 characters at most (#2372).
pub const MAX_SEALABLE_LABEL_LEN: usize =
    crate::keys::MAX_KEY_NAME_LEN - "store-".len() - 12 - ".label.".len() - "-next".len();

/// The keystore name of `label`'s key for the store whose key is named `store_name`.
pub fn label_key_name(store_name: &str, label: &str) -> String {
    // label names are short words; anything outside the key-name alphabet is folded so the name stays safe
    let safe: String = label
        .chars()
        .map(|c| if is_key_name_char(c) { c } else { '_' })
        .collect();
    format!("{store_name}.label.{safe}")
}

/// The other label in `chain` whose key could not be told apart from `label`'s, if any (#2253): a label whose key name
/// is the same (labels that differ only in characters folded to `_`, such as `a.b` and `a_b`), or whose key name is the
/// other's key name plus `-next` (the second name a rotation keeps its new key under, so rotating one would adopt, then
/// delete, the other's own key). Such labels cannot each have a key of their own, so none of them can be sealed.
pub fn label_key_conflict<'a, S: AsRef<str>>(chain: &'a [S], label: &str) -> Option<&'a str> {
    // only the part after the store name differs, so an empty store name compares them
    let mine = label_key_name("", label);
    chain.iter().map(AsRef::as_ref).find(|other| {
        if *other == label {
            return false;
        }
        let theirs = label_key_name("", other);
        theirs == mine || theirs == format!("{mine}-next") || mine == format!("{theirs}-next")
    })
}

/// The label keys one principal holds. A label it has no key for stays sealed to it.
#[derive(Default)]
pub struct LabelKeys {
    keys: HashMap<String, Key>,
}

impl LabelKeys {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, label: &str, key: Key) -> Self {
        self.keys.insert(label.to_string(), key);
        self
    }

    pub fn get(&self, label: &str) -> Option<&Key> {
        self.keys.get(label)
    }

    pub fn labels(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.keys.keys().map(String::as_str).collect();
        v.sort_unstable();
        v
    }

    /// Load the keys for `labels` that exist in `source`; a label with no key is simply not held.
    pub fn load(source: &dyn KeySource, store_name: &str, labels: &[&str]) -> Result<Self, Error> {
        let mut ring = Self::new();
        for label in labels {
            if let Some(k) = source.get(&label_key_name(store_name, label))? {
                ring.keys.insert((*label).to_string(), k);
            }
        }
        Ok(ring)
    }
}

impl std::fmt::Debug for LabelKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LabelKeys({:?})", self.labels())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::MemoryKeys;

    #[test]
    fn a_label_key_has_its_own_safe_name_per_store_and_label() {
        let a = label_key_name("store-abc", "private");
        assert_eq!(a, "store-abc.label.private");
        assert_ne!(a, label_key_name("store-abc", "secret"));
        assert_ne!(a, label_key_name("store-xyz", "private"));
        assert!(
            label_key_name("s", "we ird/label\n")
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        );
    }

    #[test]
    fn characters_outside_the_key_name_alphabet_are_folded_to_an_underscore_one_by_one() {
        assert_eq!(label_key_name("s", "a/b"), "s.label.a_b");
        assert_eq!(label_key_name("s", "a b"), "s.label.a_b");
        assert_eq!(label_key_name("s", "a.b"), "s.label.a_b");
        assert_eq!(label_key_name("s", "\u{e9}"), "s.label._");
        assert_eq!(label_key_name("s", "../x"), "s.label.___x");
        assert_eq!(label_key_name("s", "private"), "s.label.private");
        assert_eq!(label_key_name("s", "a-b_C9"), "s.label.a-b_C9");
        assert_eq!(label_key_name("s", "-"), "s.label.-");
        assert_eq!(label_key_name("s", "_"), "s.label._");
    }

    #[test]
    fn labels_that_fold_to_one_key_name_or_to_a_rotation_name_conflict() {
        let chain = [
            "low", "a.b", "a_b", "x", "x-next", "y", "y-nexts", "z", "z.next",
        ];
        // folding: `.` and `_` are one name
        assert_eq!(label_key_conflict(&chain, "a.b"), Some("a_b"));
        assert_eq!(label_key_conflict(&chain, "a_b"), Some("a.b"));
        // the rotation name of `x` is the key name of `x-next`, either way round
        assert_eq!(label_key_conflict(&chain, "x"), Some("x-next"));
        assert_eq!(label_key_conflict(&chain, "x-next"), Some("x"));
        // near misses are not conflicts
        assert_eq!(label_key_conflict(&chain, "y"), None);
        assert_eq!(label_key_conflict(&chain, "y-nexts"), None);
        assert_eq!(label_key_conflict(&chain, "low"), None);
        // `z.next` folds to `z_next`, which is not `z-next`
        assert_eq!(label_key_conflict(&chain, "z"), None);
        assert_eq!(label_key_conflict(&chain, "z.next"), None);
        // a label never conflicts with itself, and an unknown one has nothing to conflict with
        assert_eq!(label_key_conflict(&["only"], "only"), None);
        assert_eq!(label_key_conflict::<&str>(&[], "x"), None);
        // the same answers for owned names
        let owned: Vec<String> = chain.iter().map(|s| s.to_string()).collect();
        assert_eq!(label_key_conflict(&owned, "x"), Some("x-next"));
    }

    #[test]
    fn loading_returns_only_the_keys_that_exist_and_never_prints_them() {
        let src = MemoryKeys::default();
        src.put(&label_key_name("s", "private"), &Key::from_bytes([5; 32]))
            .unwrap();
        let ring = LabelKeys::load(&src, "s", &["internal", "private", "secret"]).unwrap();
        assert_eq!(ring.labels(), vec!["private"]);
        assert!(ring.get("secret").is_none());
        assert_eq!(format!("{ring:?}"), "LabelKeys([\"private\"])");
    }
}

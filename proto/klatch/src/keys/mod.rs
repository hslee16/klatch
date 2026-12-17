//! Key custody (epic #152, #155): where the store's keys live and how they are made, recovered and removed.
//!
//! A key is 32 random bytes. It is kept by a [`KeySource`]: the operating-system keystore where there is one, a
//! 0600 file where there is not (and for unattended workers). It never goes in the environment, on a command line,
//! in a log or in a `Debug` print, and it is wiped from memory when dropped.

mod bundle;
mod file;
mod key;
mod labels;
#[cfg(test)]
mod path_echo_tests;
mod recovery;
mod sealed;
mod source;

// Built on every system under test, so the stand-in `secret-tool` tests run on a macOS host too (#561).
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

/// How long a Keychain read may take, in seconds, before it is given up as waiting for a dialog. The hooks `init`
/// installs get a timeout longer than this (#1246), so the read's own message arrives before Claude Code kills the hook.
pub const KEYCHAIN_READ_LIMIT_SECS: u64 = 5;

pub use bundle::{Bundle, BundleKeys, Token};
pub use file::FileKeys;
pub(crate) use key::{
    Fault, fault_of, is_symlink_refusal, nibble, open_secret_file, push_hex, read_secret,
    read_secret_sized,
};
pub use key::{KEY_LEN, Key};
pub use labels::{LabelKeys, MAX_SEALABLE_LABEL_LEN, label_key_conflict, label_key_name};
pub use recovery::{RecoveryError, recovery_code, restore};
#[cfg(kani)]
pub(crate) use recovery::{frame_with, unframe_with};
pub(crate) use sealed::TEXT_PREFIX;
pub use sealed::{
    RevealError, is_sealed_text, looks_protected, protect, protect_text, reveal, reveal_text,
};
pub use source::{
    Error, KeySource, MAX_KEY_NAME_LEN, MemoryKeys, create, default_source, open_or_create,
    store_key_name,
};

// The macOS key source, built on every system under test so rotation can be tested against a stand-in older keystore.
#[cfg(test)]
pub(crate) use source::{FileFirst, WithOther};

#[cfg(target_os = "macos")]
pub use macos::Keychain;

#[cfg(target_os = "linux")]
pub use linux::SecretService;

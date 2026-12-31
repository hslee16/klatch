//! The command line side of the admin proof (#1233): ask for the passphrase at the terminal, set it, change it, reset
//! it. Every admin command, every launcher command (`worker`, `anchor`, `run`, `judge`) and every keystore act calls
//! `require` first and holds the `AdminProof` it returns; the functions that act take it as an argument.
//!
//! The logic (the verifier, the failure limit, the window) is `klatch::proof`; this file only connects it to the
//! terminal, the store and the clock.

use anyhow::{Result, bail};
use klatch::member::{custody, now};
use klatch::proof::{self, AdminProof, At, TtyPrompt};
use klatch::store::SqliteStore;
use std::path::Path;
use std::time::Instant;

fn at() -> At {
    At {
        unix: now(),
        mono: Instant::now(),
    }
}

/// The command line the person is being asked to approve, set by the shell for each line it runs.
static SHELL_LINE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(crate) fn set_shell_line(line: Option<String>) {
    *SHELL_LINE.lock().unwrap_or_else(|e| e.into_inner()) = line;
}

/// Text that comes from an argument, for a prompt: printable ASCII only. Every other character (a control or escape
/// character, a bidi override, a zero-width or invisible mark, a separator, a tag character, a variation selector, a
/// filler, a combining mark, any non-ASCII letter) is shown as `?`, so nothing in an argument can change what the
/// terminal draws or pass for something else. A whitelist on purpose: a blacklist of bad characters is never done.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '?'
            }
        })
        .collect()
}

/// What the passphrase approves, for the prompt: the command being run, every word of it, whole (#2259). Text is
/// whitelisted (`plain`), and nothing is cut: a flag such as `--clearance` or `--ttl` that follows a long value must
/// be on the screen when the person is asked. A command too long to show whole is not shortened here; the proof
/// refuses it before it asks (`klatch::proof::MAX_WHAT_CHARS`). A recovery code is NOT hidden here: that is decided
/// from the parsed command (`admin::run`), not from words.
pub(crate) fn describe_words(words: &[String]) -> String {
    words.iter().map(|w| plain(w)).collect::<Vec<_>>().join(" ")
}

/// `describe_words` for arguments as the OS gives them: a byte sequence that is not UTF-8 is shown lossily.
pub(crate) fn describe_os(args: &[std::ffi::OsString]) -> String {
    describe_words(
        &args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
    )
}

/// What the passphrase approves right now: the line the shell is running, else this process's own command line.
pub(crate) fn describe() -> String {
    if let Some(line) = SHELL_LINE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return line;
    }
    describe_os(&std::env::args_os().skip(1).collect::<Vec<_>>())
}

/// The proof of the person, asked for on the terminal unless this process holds an open unlock window. A refusal
/// is an error whose text says what to do and never holds what was typed. The prompt names `what`.
fn require_for(store: &SqliteStore, db: &Path, what: &str) -> Result<AdminProof> {
    let what = format!("{what} [store {}]", plain(&db.to_string_lossy()));
    proof::prove(store, &mut TtyPrompt, at(), &proof::PROCESS_WINDOW, &what)
        .map_err(|e| hinted(e, db))
}

/// A wrong passphrase also names the store it was checked against and the way out for a forgotten one (#3493).
/// Only a person at the terminal gets this far, and the reset needs the store's recovery code.
fn hinted(e: proof::ProofError, db: &Path) -> anyhow::Error {
    if e != proof::ProofError::Wrong {
        return e.into();
    }
    anyhow::anyhow!(
        "{e}\nchecked against the store {}; if it is forgotten, `klatch admin reset-passphrase` on that store sets a new one with its recovery code",
        plain(&db.to_string_lossy())
    )
}

/// `require` for a command that has not opened the store yet: the store and the proof.
pub(crate) fn open_and_require(db: &Path) -> Result<(SqliteStore, AdminProof)> {
    open_and_require_for(db, &describe())
}

pub(crate) fn open_and_require_for(db: &Path, what: &str) -> Result<(SqliteStore, AdminProof)> {
    let store = custody::open_store(db)?;
    let proof = require_for(&store, db, what)?;
    Ok((store, proof))
}

/// Whether the store can be read with the key the keystore holds (without making anything). A damaged one is told
/// apart before the ordinary open, which would change it (#2365).
pub(crate) fn store_readable(db: &Path) -> bool {
    db.exists()
        && matches!(custody::current_key(db), Ok(Some(k))
            if !klatch::store::encrypt::is_damaged(db, &k) && SqliteStore::open(db, &k).is_ok())
}

/// The proof for `recover` (store key) and `restore` when the store cannot be read, so the passphrase verifier
/// cannot either (`klatch::proof` builds it: the recovery code approves, never a bare yes). Both are followed by the
/// typed confirmation. The prompt of `restore` names the backup file and the store.
pub(super) fn recovery_proof(db: &Path, act: &super::route::Keystore) -> Result<AdminProof> {
    use super::route::{KeyAct, Keystore};
    eprintln!(
        "the store cannot be read, so the admin passphrase cannot be checked; this act is approved by the recovery code and the typed confirmation instead"
    );
    match act {
        Keystore::Key(KeyAct::Recover { code, .. }) => {
            let code = code
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("no recovery code was read"))?;
            Ok(proof::recovery_proof_for_recover(db, code)?)
        }
        Keystore::Key(KeyAct::Restore { file }) => {
            let what = format!(
                "admin restore {} [store {}]",
                plain(&file.to_string_lossy()),
                plain(&db.to_string_lossy())
            );
            Ok(proof::recovery_proof_for_restore(
                db,
                &mut TtyPrompt,
                &what,
            )?)
        }
        _ => anyhow::bail!("only recover and restore can be approved without the store"),
    }
}

/// The proof for `restore FILE` where there is no key and nothing at the store path (#2367): the recovery code
/// approves it only if it opens the backup. The key it makes comes back with the proof.
pub(super) fn recovery_proof_onto_nothing(
    db: &Path,
    file: &Path,
) -> Result<(AdminProof, klatch::keys::Key)> {
    eprintln!(
        "there is no store and no key here, so the admin passphrase cannot be checked; this act is approved by the recovery code (which must open the backup) and the typed confirmation instead"
    );
    let what = format!(
        "admin restore {} [store {}]",
        plain(&file.to_string_lossy()),
        plain(&db.to_string_lossy())
    );
    Ok(proof::recovery_proof_for_restore_onto_nothing(
        db,
        file,
        &mut TtyPrompt,
        &what,
    )?)
}

/// `klatch admin init-passphrase`: set the first passphrase, or change the one set (the old one is asked for first).
pub(crate) fn init_passphrase(db: &Path) -> Result<()> {
    let store = custody::open_store(db)?;
    if proof::is_set(&store).map_err(anyhow::Error::from)? {
        proof::change(&store, &mut TtyPrompt, at(), &proof::PROCESS_WINDOW)
            .map_err(|e| hinted(e, db))?;
        println!("the admin passphrase was changed");
        return Ok(());
    }
    // The first passphrase has nothing to prove against, so it cannot tell a person from a program that has a
    // terminal. Before anything else: a person sets it right after installing, on a terminal of their own.
    if klatch::member::discover_session().is_ok() {
        bail!(
            "the first admin passphrase is set by a person, not from inside a coding-agent session; run `klatch admin init-passphrase` in a terminal of your own"
        );
    }
    proof::init(&store, &mut TtyPrompt, at(), &proof::PROCESS_WINDOW)?;
    println!(
        "the admin passphrase is set; every admin, worker, anchor, run and judge command now asks for it at the terminal"
    );
    Ok(())
}

/// `klatch admin reset-passphrase`: a new passphrase for a person who forgot the old one, proved by the store's
/// recovery code (`klatch admin recovery` showed it).
pub(crate) fn reset_passphrase(db: &Path) -> Result<()> {
    let store = custody::open_store(db)?;
    let key = custody::current_key(db)?
        .ok_or_else(|| anyhow::anyhow!("this store has no key, so it has no recovery code"))?;
    let expected = klatch::keys::recovery_code(&key);
    proof::reset(
        &store,
        &expected,
        &mut TtyPrompt,
        at(),
        &proof::PROCESS_WINDOW,
    )?;
    println!("the admin passphrase was reset");
    Ok(())
}

/// `klatch admin unlock-window`: show the window, or set it (or put the default back).
pub(crate) fn unlock_window(
    store: &SqliteStore,
    proof: &AdminProof,
    secs: Option<i64>,
    off: bool,
) -> Result<()> {
    if secs.is_none() && !off {
        println!(
            "the unlock window is {} seconds (it applies to the commands of one long-lived process, `klatch admin shell`)",
            proof::window_len(store).as_secs()
        );
        return Ok(());
    }
    proof::set_window(store, proof, secs, now())?;
    println!(
        "the unlock window is now {} seconds",
        proof::window_len(store).as_secs()
    );
    Ok(())
}

/// A proof for a test of a command function. It is made in a store of its own (in memory), so a test that needs the
/// directory to have no key still has none: the proof is a value, and the same path a person's typing takes makes it.
#[cfg(test)]
pub(crate) fn proof_for_tests() -> AdminProof {
    use klatch::proof::{Cost, ProofError, Verifier};
    struct Typed(&'static str);
    impl proof::Prompt for Typed {
        fn secret(&mut self, _: &str) -> Result<zeroize::Zeroizing<String>, ProofError> {
            Ok(zeroize::Zeroizing::new(self.0.to_string()))
        }
    }
    let store = SqliteStore::open_in_memory().unwrap();
    let cheap = Cost {
        m_kib: 64,
        t: 1,
        p: 1,
    };
    proof::store_verifier(
        &store,
        &Verifier::create("a test passphrase", cheap).unwrap(),
        1,
    )
    .unwrap();
    proof::prove(
        &store,
        &mut Typed("a test passphrase"),
        at(),
        &klatch::proof::Unlock::new(),
        "a test",
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::describe_words;

    fn d(words: &[&str]) -> String {
        describe_words(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn control_characters_escapes_bidi_overrides_and_zero_width_marks_are_stripped() {
        let shown = d(&[
            "admin",
            "close",
            "lob\u{202e}by\u{1b}[31m\u{200b}\r\nx\u{2066}y\u{feff}",
        ]);
        for bad in [
            '\u{202e}', '\u{1b}', '\u{200b}', '\r', '\n', '\u{2066}', '\u{feff}',
        ] {
            assert!(!shown.contains(bad), "{bad:?} in {shown:?}");
        }
        assert!(shown.starts_with("admin close lob"), "{shown}");
    }

    /// #2259: nothing after the command is cut, so a flag behind a long value is on the screen.
    #[test]
    fn a_long_command_is_shown_whole_so_a_flag_behind_a_long_value_is_seen() {
        let long = "x".repeat(300);
        let shown = d(&[
            "admin",
            "export",
            "--parent",
            &long,
            "--clearance",
            "private",
            "--ttl",
            "9999999",
        ]);
        assert_eq!(
            shown,
            format!("admin export --parent {long} --clearance private --ttl 9999999")
        );
        assert!(
            !shown.contains("unseen") && !shown.contains("more words"),
            "{shown}"
        );
    }
}

#[cfg(test)]
mod describe_tests {
    use super::{describe_os, describe_words};
    use std::ffi::OsString;

    fn d(words: &[&str]) -> String {
        describe_words(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_room_or_member_named_recover_hides_nothing() {
        let shown = d(&["admin", "close", "recover"]);
        assert_eq!(shown, "admin close recover");
        let shown = d(&["admin", "remove", "recover", "--room", "lobby"]);
        assert_eq!(shown, "admin remove recover --room lobby");
        // inside the shell the family is the first word too
        assert_eq!(
            d(&["admin", "label", "recover", "private"]),
            "admin label recover private"
        );
    }

    #[test]
    fn only_printable_ascii_is_shown_and_every_other_class_becomes_a_placeholder() {
        for (name, ch) in [
            ("line separator", '\u{2028}'),
            ("paragraph separator", '\u{2029}'),
            ("tag character", '\u{e0041}'),
            ("variation selector", '\u{fe0f}'),
            ("hangul filler", '\u{3164}'),
            ("braille blank", '\u{2800}'),
            ("interlinear annotation", '\u{fff9}'),
            ("object replacement", '\u{fffc}'),
            ("combining mark", '\u{0301}'),
            ("right to left override", '\u{202e}'),
            ("zero width space", '\u{200b}'),
            ("escape", '\u{1b}'),
            ("newline", '\n'),
            ("carriage return", '\r'),
            ("a non-ASCII letter", 'é'),
        ] {
            let shown = d(&["admin", "close", &format!("a{ch}b")]);
            assert_eq!(shown, "admin close a?b", "{name}");
        }
        assert_eq!(
            d(&["admin", "close", "Room_1.x-y"]),
            "admin close Room_1.x-y"
        );
    }

    #[test]
    fn arguments_that_are_not_utf8_are_shown_lossily_and_never_panic() {
        use std::os::unix::ffi::OsStringExt;
        let bad = OsString::from_vec(vec![b'a', 0xff, 0xfe, b'b']);
        let shown = describe_os(&[OsString::from("admin"), OsString::from("close"), bad]);
        assert_eq!(shown, "admin close a??b");
    }

    #[test]
    fn a_long_word_is_shown_whole_with_nothing_cut_and_no_digest() {
        let word = format!("{}{}{}", "H".repeat(20), "m".repeat(60), "T".repeat(20));
        let shown = d(&["admin", "close", &word]);
        assert_eq!(shown, format!("admin close {word}"));
        assert!(!shown.contains("sha256"));
    }

    #[test]
    fn many_words_are_all_shown() {
        let words: Vec<String> = (0..60).map(|i| format!("w{i:02}-padding")).collect();
        let mut line = vec!["admin".to_string(), "scrub-add".to_string()];
        line.extend(words.clone());
        let shown = describe_words(&line);
        assert_eq!(shown, format!("admin scrub-add {}", words.join(" ")));
    }

    #[test]
    fn a_word_at_the_limit_is_shown_whole() {
        let word = "x".repeat(48);
        assert_eq!(d(&["admin", "close", &word]), format!("admin close {word}"));
    }
}

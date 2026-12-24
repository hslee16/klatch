//! The Linux Secret Service, through the `secret-tool` command: the secret goes in on standard input and comes out on
//! standard output, never in an argument. The Rust Secret Service crates need system D-Bus libraries and a running
//! session bus at build time; the command needs neither, and its absence is a clean fallback to a key file.
//!
//! Every call is bounded in time and has no terminal, so a keyring that wants a dialog (a locked collection on a box
//! with no display) fails instead of waiting for someone who is not there (#383).

use crate::keys::source::check_name;
use crate::keys::{Error, KEY_LEN, Key, KeySource, nibble, push_hex};
use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// How long one `secret-tool` call may take. A healthy call is a few milliseconds; this only ends a hang.
const CALL_LIMIT: Duration = Duration::from_secs(10);

/// What the error of a call that was ended at the limit says, so a hang can be told from other failures (the same
/// words as the message in `run_program`, which is written out there for the echo guard; a test holds them together).
const HUNG: &str = "did not answer within";

/// The service name every klatch key is stored under.
const SERVICE: &str = "klatch";

/// The programs this backend starts.
#[derive(Clone, Copy)]
enum Program {
    SecretTool,
    Busctl,
    /// Asks what `busctl` asks, on a box that has none (Alpine, minimal containers, #563).
    DbusSend,
}

impl Program {
    fn name(self) -> &'static str {
        match self {
            Self::SecretTool => "secret-tool",
            Self::Busctl => "busctl",
            Self::DbusSend => "dbus-send",
        }
    }
}

/// What a read of one key name said.
type EarlyRead = (String, Result<Option<Key>, Error>);

pub struct SecretService {
    service: String,
    /// A `PATH` to run it under instead of the inherited one: how the unit tests put a stand-in first.
    path: Option<std::ffi::OsString>,
    limit: Duration,
    /// What the lookup made while detecting read, for the key name it was made for: the first `get` of that name
    /// takes it instead of asking the keyring a second time (#562). Used once, so a later `get` is never stale.
    prefetched: std::cell::RefCell<Option<EarlyRead>>,
}

/// Whether a failed `Locked` lookup says the default collection does not exist. The text differs by daemon:
/// gnome-keyring says "Object does not exist at path", others "Unknown object", ksecretd (KWallet) and KeePassXC say
/// "No such object path" (#563).
fn collection_is_missing(text: &str) -> bool {
    ["Unknown object", "does not exist", "No such object path"]
        .iter()
        .any(|phrase| text.contains(phrase))
}

impl SecretService {
    /// A Secret Service backend if `secret-tool` is installed and answers on the session bus; `None` otherwise. A
    /// bus address that points nowhere (an ssh login or a cron job can inherit one) counts as no service, so the
    /// caller falls back to a key file instead of failing on every command. The service is asked for the key
    /// `name` the caller is about to read, so the question that proves the service answers is also the first read
    /// and a command makes one keyring call, not two.
    pub fn detect(name: &str) -> Option<Self> {
        Self::detect_in(SERVICE, name)
    }

    /// `detect` under another service name, so the tests against a real keyring each get items of their own.
    #[doc(hidden)]
    pub fn detect_in(service: &str, name: &str) -> Option<Self> {
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS")?;
        Self {
            service: service.to_string(),
            path: None,
            limit: CALL_LIMIT,
            prefetched: Default::default(),
        }
        .probe(name)
    }

    /// Read the key `name` once; keep the service if it answered, with that read held for the first `get`.
    fn probe(self, name: &str) -> Option<Self> {
        // A missing item, a locked keyring and a malformed item are all answers from a service that is there; only
        // a failure to reach it (a bus that is gone, a call that hangs, no `secret-tool`) is not.
        let first = self.get(name);
        let answers = !matches!(first, Err(Error::Store(_)));
        *self.prefetched.borrow_mut() = Some((name.to_string(), first));
        answers.then_some(self)
    }

    fn attrs<'a>(&'a self, name: &'a str) -> [&'a str; 4] {
        ["service", &self.service, "name", name]
    }

    /// Run `secret-tool` with `input` on standard input (never a terminal) and wait at most the limit for it.
    ///
    /// A call that hangs may be a provider blocked on a dialog behind a locked or unexposed collection (KeePassXC does
    /// this, #2219), and the bus still answers the `Locked` property then. So after a hang the state is asked, and a
    /// locked or missing collection is reported as locked, as a silent miss would be (#561); otherwise a hang would
    /// read as "no service" and the caller would fall back to a key file behind a locked keyring. A hang with the
    /// collection unlocked (a prompt waiting for a person) stays the "did not answer" failure.
    fn run(&self, args: &[&str], input: Option<&[u8]>) -> Result<Output, Error> {
        let got = self.run_program(Program::SecretTool, args, input);
        if matches!(&got, Err(Error::Store(m)) if m.contains(HUNG)) {
            self.require_readable()?;
        }
        got
    }

    /// What a silent failure of `secret-tool` hides. A lookup or a clear that finds nothing, and one that cannot
    /// read a locked collection or one that does not exist, all exit 1 and say nothing, so the answer comes from the
    /// default collection's `Locked` property over D-Bus (`ask_bus`). Asked only after a silent miss, never on a
    /// hit, so a key that is found costs no extra call (#562). When neither bus program is there, or one says
    /// something unexpected, the state is unknown and the miss stays a miss: custody still refuses to make a key for
    /// an existing encrypted store, so a read costs a less specific message and nothing else.
    fn require_readable(&self) -> Result<(), Error> {
        const COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";
        let asked = self.ask_bus(
            &[
                "--user",
                "get-property",
                "org.freedesktop.secrets",
                COLLECTION,
                "org.freedesktop.Secret.Collection",
                "Locked",
            ],
            &[
                COLLECTION,
                "org.freedesktop.DBus.Properties.Get",
                "string:org.freedesktop.Secret.Collection",
                "string:Locked",
            ],
        );
        let Some((tool, out)) = asked else {
            return Ok(());
        };
        if !out.status.success() {
            return if collection_is_missing(&said(&out)) {
                Err(Error::Locked(
                    "the keyring has no default collection (no login keyring was created or unlocked); \
                     unlock or create it, then try again. klatch made no new key"
                        .into(),
                ))
            } else {
                Ok(())
            };
        }
        let reply = String::from_utf8_lossy(&out.stdout);
        let locked = match tool {
            // `dbus-send` prints a header line, then `variant       boolean true`
            Program::DbusSend => reply
                .split_whitespace()
                .rev()
                .take(2)
                .eq(["true", "boolean"]),
            _ => reply.trim() == "b true",
        };
        match locked {
            true => Err(Error::Locked(
                "the keyring is locked and there is nothing here to unlock it on; unlock it (log in on the \
                 desktop, or `secret-tool` after unlocking), then try again. klatch made no new key"
                    .into(),
            )),
            false => Ok(()),
        }
    }

    /// One question to the secret service on the session bus: `busctl` (part of systemd) with `busctl_args`, or, when
    /// `busctl` cannot be started, `dbus-send` (part of dbus itself, so there wherever a session bus is) with `send`,
    /// the object path, the method and its arguments. A `busctl` that hangs is not asked again another way. `None` when
    /// nothing answered.
    fn ask_bus(&self, busctl_args: &[&str], send: &[&str]) -> Option<(Program, Output)> {
        match self.run_program(Program::Busctl, busctl_args, None) {
            Ok(out) => Some((Program::Busctl, out)),
            Err(Error::Store(m)) if !m.contains(HUNG) => {
                let mut args = vec![
                    "--session",
                    "--print-reply",
                    "--dest=org.freedesktop.secrets",
                ];
                args.extend(send);
                let out = self.run_program(Program::DbusSend, &args, None).ok()?;
                Some((Program::DbusSend, out))
            }
            Err(_) => None,
        }
    }

    /// After a silent `clear` on an unlocked collection: is the item really gone? A missing item and a provider that
    /// refuses to delete (KeePassXC 2.7.10 exits 1 silently and keeps the item, #2220) look the same, so the service's
    /// `SearchItems` is asked over D-Bus; a match left in either the unlocked or the locked list is a failed revoke.
    /// When the bus cannot be asked, or its answer is not understood, the state is unknown and the clear stays a
    /// success, as before, so this only ever turns a false success into an error.
    fn require_gone(&self, name: &str) -> Result<(), Error> {
        let wanted = format!("dict:string:string:service,{},name,{name}", self.service);
        let asked = self.ask_bus(
            &[
                "--user",
                "call",
                "org.freedesktop.secrets",
                "/org/freedesktop/secrets",
                "org.freedesktop.Secret.Service",
                "SearchItems",
                "a{ss}",
                "2",
                "service",
                &self.service,
                "name",
                name,
            ],
            &[
                "/org/freedesktop/secrets",
                "org.freedesktop.Secret.Service.SearchItems",
                &wanted,
            ],
        );
        let Some((tool, out)) = asked else {
            return Ok(());
        };
        let reply = String::from_utf8_lossy(&out.stdout);
        let left = match tool {
            Program::DbusSend => dbus_send_matches(&reply),
            _ => search_matches(&reply),
        };
        if out.status.success() && left.is_some_and(|n| n > 0) {
            return Err(Error::Store(
                "the secret service refused to delete the key: `secret-tool clear` exited silently and the \
                 item is still there, so the key was not revoked"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Run `program` with `input` on standard input (never a terminal) and wait at most the limit for it.
    fn run_program(
        &self,
        tool: Program,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<Output, Error> {
        let program = tool.name();
        let fail = |e: std::io::Error| Error::Store(format!("{program}: {e}"));
        // literal names, so the source check can see every program klatch starts (tests/no_telemetry.rs)
        let mut command = match tool {
            Program::SecretTool => Command::new("secret-tool"),
            Program::Busctl => Command::new("busctl"),
            Program::DbusSend => Command::new("dbus-send"),
        };
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        let mut child = command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(fail)?;
        // closing standard input (the take drops it) is what tells `store` the secret has ended
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::Store(format!("{program}: no input")))?;
        if let Some(bytes) = input {
            stdin.write_all(bytes).map_err(fail)?;
        }
        drop(stdin);
        let start = Instant::now();
        while child.try_wait().map_err(fail)?.is_none() {
            if over_limit(start.elapsed(), self.limit) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Store(format!(
                    "{program} did not answer within {} seconds; the keyring may be waiting for a dialog",
                    self.limit.as_secs().max(1)
                )));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        child.wait_with_output().map_err(fail)
    }
}

/// Has a call run past its limit? Strictly past: a call that ends exactly at the limit has not hung. A function of its
/// own so a test can pin the boundary, which a real clock never lands on.
fn over_limit(elapsed: Duration, limit: Duration) -> bool {
    elapsed > limit
}

/// How many items a `SearchItems` reply from `busctl` lists, unlocked and locked together: the reply prints as
/// `aoao 1 "/path" 0` (a count, that many paths, then the same for the locked list). `None` when it is not that shape.
fn search_matches(text: &str) -> Option<usize> {
    let mut words = text.split_whitespace();
    if words.next()? != "aoao" {
        return None;
    }
    let mut total = 0;
    for _ in 0..2 {
        let n: usize = words.next()?.parse().ok()?;
        for _ in 0..n {
            words.next()?;
        }
        total += n;
    }
    Some(total)
}

/// `search_matches` for a `dbus-send` reply: two `array [` blocks (unlocked, locked) with an `object path` line per
/// item. `None` when it is not that shape.
fn dbus_send_matches(text: &str) -> Option<usize> {
    let lines = || text.lines().map(str::trim);
    (lines().filter(|l| *l == "array [").count() == 2)
        .then(|| lines().filter(|l| l.starts_with("object path \"")).count())
}

/// What the command said on standard error, flattened to one line for a message (it never holds the secret).
fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The key as hex, in a buffer wiped when dropped (#2248).
fn hex(bytes: &[u8]) -> Zeroizing<String> {
    let mut s = Zeroizing::new(String::with_capacity(bytes.len() * 2));
    push_hex(&mut s, bytes);
    s
}

/// The key in a `lookup` reply: exactly 64 hex digits, whitespace around them ignored. Read as bytes, never sliced as
/// text, so a reply with multibyte characters is refused instead of panicking at a character boundary (#2249).
fn unhex(reply: &[u8]) -> Option<Key> {
    let s = reply.trim_ascii();
    if s.len() != KEY_LEN * 2 {
        return None;
    }
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    let (pairs, _) = s.as_chunks::<2>();
    for (o, pair) in out.iter_mut().zip(pairs) {
        *o = nibble(pair[0])? << 4 | nibble(pair[1])?;
    }
    Key::from_slice(&*out)
}

impl KeySource for SecretService {
    fn get(&self, name: &str) -> Result<Option<Key>, Error> {
        // the read made while detecting answers the first ask for its name (#562)
        let early = self.prefetched.borrow_mut().take();
        if let Some((asked, result)) = early
            && asked == name
        {
            return result;
        }
        check_name(name)?;
        let mut args = vec!["lookup"];
        args.extend(self.attrs(name));
        let out = self.run(&args, None)?;
        if !out.status.success() {
            // not found exits non-zero and is silent, and so does a locked collection: ask which it was (#561);
            // anything said is a failure to reach the service
            return match said(&out) {
                m if m.is_empty() => self.require_readable().map(|()| None),
                m => Err(Error::Store(format!("secret-tool: {m}"))),
            };
        }
        if out.stdout.is_empty() {
            // exit 0 means the item exists; a missing item exits 1 (measured on gnome-keyring, KWallet and KeePassXC).
            // An empty secret is an item whose secret was lost (KWallet killed with SIGKILL, #2221), not a missing key,
            // so it is refused: "no key" would let a command make a second key for an existing store.
            return Err(Error::Bad(format!(
                "secret service item {} exists but its secret is empty (the keyring lost it, for example after a \
                 crash); restore the key from its recovery code, or remove the item, then try again",
                crate::domain::shown(name)
            )));
        }
        // the reply is the key in hex: held in a wiped buffer and read in place, never copied into a plain String
        let stdout = Zeroizing::new(out.stdout);
        unhex(&stdout).map(Some).ok_or_else(|| {
            Error::Bad(format!(
                "secret service item {name} is not a {KEY_LEN}-byte key"
            ))
        })
    }

    fn put(&self, name: &str, key: &Key) -> Result<(), Error> {
        self.prefetched.borrow_mut().take();
        check_name(name)?;
        let mut args = vec!["store", "--label", "klatch key"];
        args.extend(self.attrs(name));
        let out = self.run(&args, Some(hex(key.expose()).as_bytes()))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(Error::Store(format!(
                "secret-tool could not store the key: {}",
                said(&out)
            )))
        }
    }

    fn delete(&self, name: &str) -> Result<(), Error> {
        self.prefetched.borrow_mut().take();
        check_name(name)?;
        let mut args = vec!["clear"];
        args.extend(self.attrs(name));
        let out = self.run(&args, None)?;
        // clearing a missing item exits non-zero and is silent; that is not an error here, but a locked collection
        // is just as silent and the key is still there, so a revoke must not report success (#561)
        match said(&out) {
            _ if out.status.success() => Ok(()),
            m if m.is_empty() => {
                self.require_readable()?;
                self.require_gone(name)
            }
            m => Err(Error::Store(format!("secret-tool: {m}"))),
        }
    }

    fn describe(&self) -> &'static str {
        "secret-service"
    }
}

// the tests that start a child of the test binary live in a file of their own, which the program-start guard lists
#[cfg(test)]
mod survivor_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// The limit the stand-in tools run under in these tests, in place of the production `CALL_LIMIT` of 10 s. A stand-in
    /// answers in milliseconds, but on a machine loaded by other gates and benches one start of `sh` can take seconds,
    /// and a call that ran past 10 s was ended and reported as "did not answer" (#1489). Only the test that wants a hang
    /// ended sets a short limit itself.
    const CALL_LIMIT: Duration = Duration::from_secs(120);

    #[test]
    fn the_hex_form_round_trips_and_rejects_anything_else() {
        let b = [0xAB; KEY_LEN];
        assert!(unhex(hex(&b).as_bytes()).unwrap() == Key::from_bytes(b));
        assert!(unhex(format!("{}\n", hex(&b).as_str()).as_bytes()).unwrap() == Key::from_bytes(b));
        assert!(unhex(b"abcd").is_none());
        assert!(unhex("zz".repeat(KEY_LEN).as_bytes()).is_none());
        assert!(unhex("+f".repeat(KEY_LEN).as_bytes()).is_none());
        assert!(unhex("a\u{e9}".repeat(KEY_LEN / 2 + 8).as_bytes()).is_none());
        // fuzz-style: a multibyte character at every position of a 64-byte reply, of every width
        for ch in ['\u{e9}', '\u{20ac}', '\u{1F511}'] {
            for at in 0..=(KEY_LEN * 2 - ch.len_utf8()) {
                let mut s = "a".repeat(KEY_LEN * 2 - ch.len_utf8());
                s.insert(at, ch);
                assert_eq!(s.len(), KEY_LEN * 2);
                assert!(unhex(s.as_bytes()).is_none(), "{ch:?} at {at}");
            }
        }
        // and arbitrary bytes: nothing but exactly 64 hex digits is a key
        for first in 0..=255u8 {
            let mut s = vec![b'a'; KEY_LEN * 2];
            s[0] = first;
            assert_eq!(unhex(&s).is_some(), first.is_ascii_hexdigit(), "{first}");
        }
    }

    /// What a reply of `secret-tool lookup` does to `get`: the answer, or the text of the refusal. A reply that is not a
    /// key must be a refusal that does not echo the reply, never a panic (#2249).
    fn reply_gives(reply_shell: &str) -> Result<Key, String> {
        let (svc, _dir) = with_fake(&format!("printf '%s\\n' {reply_shell}"), CALL_LIMIT);
        match svc.get("store-a") {
            Ok(Some(k)) => Ok(k),
            Ok(None) => Err("no key".into()),
            Err(e) => Err(e.to_string()),
        }
    }

    #[test]
    fn a_reply_with_multibyte_text_of_key_length_is_refused_not_a_panic() {
        // 64 bytes, but a two-byte character straddles a pair boundary at every position: slicing the string by byte
        // index panicked ("not a char boundary") and put the reply in the panic message
        for at in [0usize, 1, 2, 31, 62] {
            let mut s = "a".repeat(64 - 2);
            s.insert(at, '\u{e9}');
            assert_eq!(s.len(), 64);
            let err = reply_gives(&format!("'{s}'")).expect_err("a key?");
            assert!(err.contains("is not a 32-byte key"), "{err}");
            assert!(!err.contains('\u{e9}'), "the reply was echoed: {err}");
        }
        // four-byte characters and a lone continuation byte
        let four = format!("{}{}", "a".repeat(60), "\u{1F511}");
        assert_eq!(four.len(), 64);
        assert!(
            reply_gives(&format!("'{four}'"))
                .unwrap_err()
                .contains("is not a 32-byte key")
        );
        assert!(
            reply_gives(&format!("\"$(printf '{}\\200')\"", "a".repeat(63)))
                .unwrap_err()
                .contains("is not a 32-byte key")
        );
    }

    #[test]
    fn a_reply_with_a_sign_or_other_non_hex_digit_is_refused() {
        // `u8::from_str_radix("+f", 16)` is Ok(15): a planted `+f+f...` used to parse as a key
        for bad in ["+f", "-f", " f", "0x", "f\u{ff10}"] {
            let reply = bad.repeat(64 / bad.chars().count());
            if reply.len() != 64 {
                continue;
            }
            let err = reply_gives(&format!("'{reply}'")).unwrap_err();
            assert!(err.contains("is not a 32-byte key"), "{bad}: {err}");
        }
        let err = reply_gives(&format!("'{}'", "+f".repeat(32))).unwrap_err();
        assert!(err.contains("is not a 32-byte key"), "{err}");
    }

    #[test]
    fn a_reply_of_hex_in_either_case_with_a_trailing_newline_is_a_key() {
        let lower = hex(&[0xAB; KEY_LEN]);
        let upper = lower.to_uppercase();
        for reply in [lower.as_str(), upper.as_str()] {
            let k = reply_gives(&format!("'{reply}'")).unwrap();
            assert!(k == Key::from_bytes([0xAB; KEY_LEN]));
        }
    }

    /// What every stand-in tool runs: it reads the body of the test that made it from the file beside the link it was
    /// started through (`$0` is that link), so one script serves every fake in every test.
    const TRAMPOLINE: &str = "#!/bin/sh\n[ -n \"$KLATCH_FAKE_PROBE\" ] && exit 0\n. \"$0.body\"\n";

    /// The one shared script the stand-in tools are links to, made once per machine and never changed afterwards. Why
    /// shared: a freshly written executable costs about 150 ms the first time it is started on macOS, and under load
    /// those starts queue for seconds, which made every test that wrote its own script take 3 to 8 s (#1353). It is
    /// found again by its content, and only trusted when it is ours and nobody else can write it; otherwise this
    /// process makes a private copy.
    fn trampoline(private: &std::path::Path) -> std::path::PathBuf {
        use std::hash::{Hash, Hasher};
        use std::os::unix::fs::MetadataExt;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        TRAMPOLINE.hash(&mut h);
        let shared = std::env::temp_dir().join(format!("klatch-fake-tool-{:016x}", h.finish()));
        let make = |to: &std::path::Path| {
            std::fs::write(to, TRAMPOLINE).unwrap();
            std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        // The file is made under a private name and linked into place, so a half written script is never seen and the
        // first maker wins; `hard_link` fails when the name is taken, which is fine.
        let tmp = private.join("trampoline.tmp");
        make(&tmp);
        let mine = std::fs::metadata(&tmp).unwrap().uid();
        let _ = std::fs::hard_link(&tmp, &shared);
        let trusted = std::fs::metadata(&shared).is_ok_and(|m| {
            m.uid() == mine
                && m.mode() & 0o022 == 0
                && std::fs::read_to_string(&shared).is_ok_and(|c| c == TRAMPOLINE)
        });
        if trusted {
            let _ = std::fs::remove_file(&tmp);
            shared
        } else {
            tmp
        }
    }

    /// A stand-in tool `name` in `dir` that runs `body`: a link to the shared script, with the body in a file beside it.
    fn install_tool(dir: &std::path::Path, name: &str, body: &str) {
        let link = dir.join(name);
        std::fs::write(dir.join(format!("{name}.body")), format!("{body}\n")).unwrap();
        // a test may install the same tool again with another body, as writing the file again once did
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(trampoline(dir), &link).unwrap();
        // Another test thread may fork while the file is open for writing, and a child briefly holds that handle:
        // executing the script then fails with "Text file busy". Wait until it can be executed (CI flake, #570).
        // (sh execs the script and reports exit code 126 for "Text file busy".)
        let give_up = Instant::now() + Duration::from_secs(60);
        loop {
            let status = std::process::Command::new("sh")
                .args(["-c", "exec \"$0\""])
                .arg(&link)
                .env("KLATCH_FAKE_PROBE", "1")
                .stderr(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .status();
            match status {
                Ok(s) if s.code() == Some(126) => {
                    // a bounded wait, and a loud end: going on with a script that cannot be started would fail the
                    // test later with a message that does not say why
                    assert!(
                        Instant::now() < give_up,
                        "{name}: still \"Text file busy\" after 60 s (#570)"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => break,
            }
        }
    }

    /// A stand-in `secret-tool`: a shell script with the given body, in a directory of its own.
    pub(super) fn fake(body: &str) -> (std::ffi::OsString, crate::store::test_dir::TestDir) {
        let dir = crate::store::test_dir::TestDir::new("fake");
        install_tool(&dir, "secret-tool", body);
        (format!("{}:/usr/bin:/bin", dir.display()).into(), dir)
    }

    /// A stand-in `busctl` in `dir`, with the given body: what the collection's `Locked` property reads as (#561).
    fn install_busctl(dir: &std::path::Path, body: &str) {
        install_tool(dir, "busctl", body);
    }

    /// A silent miss from `secret-tool` and a `busctl` that says `bus_body`.
    fn with_fake_bus(bus_body: &str) -> (SecretService, crate::store::test_dir::TestDir) {
        let (svc, dir) = with_fake("exit 1", CALL_LIMIT);
        install_busctl(&dir, bus_body);
        (svc, dir)
    }

    /// What gnome-keyring's own bus answers (seen in the container, #561).
    const GONE_GNOME: &str = "echo \"Failed to get property Locked on interface org.freedesktop.Secret.Collection: Object does not exist at path \u{201c}/org/freedesktop/secrets/collection/login\u{201d}\" >&2; exit 1";

    /// What ksecretd (KWallet) and KeePassXC answer when no wallet or exposed database exists, seen in the containers
    /// (#563): the default alias is simply not on the bus.
    const GONE_KDE_KEEPASS: &str = "echo \"Failed to get property Locked on interface org.freedesktop.Secret.Collection: No such object path '/org/freedesktop/secrets/aliases/default'\" >&2; exit 1";

    const GONE: &str = "echo \"Failed to get property Locked: Unknown object '/org/freedesktop/secrets/aliases/default'.\" >&2; exit 1";

    #[test]
    fn a_silent_miss_on_a_locked_keyring_is_a_locked_error_not_no_key() {
        let (svc, _dir) = with_fake_bus("echo 'b true'");
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("locked") && m.contains("no new key")),
            "{got:?}"
        );
    }

    #[test]
    fn a_silent_miss_with_no_login_collection_is_a_locked_error_not_no_key() {
        let (svc, _dir) = with_fake_bus(GONE);
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("no default collection")),
            "{got:?}"
        );
    }

    #[test]
    fn gnome_keyrings_wording_for_a_missing_collection_is_a_locked_error_too() {
        let (svc, _dir) = with_fake_bus(GONE_GNOME);
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("no default collection")),
            "{got:?}"
        );
    }

    #[test]
    fn kwallet_and_keepassxc_wording_for_a_missing_collection_is_a_locked_error_too() {
        let (svc, _dir) = with_fake_bus(GONE_KDE_KEEPASS);
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("no default collection")),
            "{got:?}"
        );
        assert!(matches!(svc.delete("store-a"), Err(Error::Locked(_))));
    }

    /// The limit for the tests of a call that hangs: long enough for a stand-in `busctl` to start on a loaded machine
    /// (#1489), short enough that a hang costs seconds, not the production ten.
    const HANG_LIMIT: Duration = Duration::from_secs(2);

    /// A `secret-tool` that never answers and a `busctl` that says `bus_body`: KeePassXC with its database open but
    /// locked, or not exposed, blocks every call on a prompt while the bus still answers the `Locked` property (#2219).
    fn hanging_with_bus(bus_body: &str) -> (SecretService, crate::store::test_dir::TestDir) {
        let (svc, dir) = with_fake("sleep 60", HANG_LIMIT);
        install_busctl(&dir, bus_body);
        (svc, dir)
    }

    #[test]
    fn a_call_that_hangs_on_a_locked_keyring_is_a_locked_error_not_a_service_that_does_not_answer()
    {
        // Measured against KeePassXC 2.7.10 (#2219): `Locked` is `b true` and every secret-tool call blocks. A hang
        // that was reported as "did not answer" made `detect` return none and the key source fell back to a key
        // file, the fallback #561 says a locked keyring must never get.
        let (svc, _dir) = hanging_with_bus("echo 'b true'");
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("locked") && m.contains("no new key")),
            "{got:?}"
        );
        let key = Key::from_bytes([1; KEY_LEN]);
        assert!(matches!(svc.put("store-a", &key), Err(Error::Locked(_))));
        assert!(matches!(svc.delete("store-a"), Err(Error::Locked(_))));
    }

    #[test]
    fn a_call_that_hangs_with_no_default_collection_is_a_locked_error_too() {
        // KeePassXC with the database unlocked but no group exposed (measured, #2219): no alias, and the same hang
        let (svc, _dir) = hanging_with_bus(GONE_KDE_KEEPASS);
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("no default collection")),
            "{got:?}"
        );
    }

    #[test]
    fn a_hang_on_a_locked_keyring_is_a_service_that_answers_so_there_is_no_key_file_fallback() {
        let (path, dir) = fake("sleep 60");
        install_busctl(&dir, "echo 'b true'");
        let svc = SecretService {
            service: "klatch-unit".into(),
            path: Some(path),
            limit: HANG_LIMIT,
            prefetched: Default::default(),
        }
        .probe("store-a");
        let svc = svc.expect("a locked keyring is a service that is there; detect must keep it");
        assert!(matches!(svc.get("store-a"), Err(Error::Locked(_))));
    }

    #[test]
    fn a_hang_on_an_unlocked_keyring_stays_a_failure_to_answer() {
        // an unlocked collection that still blocks is a prompt waiting for a person (KeePassXC's Access Request,
        // #2219); nothing says locked, so it stays the "did not answer" error it was
        let (svc, _dir) = hanging_with_bus("echo 'b false'");
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Store(m)) if m.contains("did not answer")),
            "{got:?}"
        );
    }

    #[test]
    fn a_silent_miss_on_an_unlocked_keyring_is_still_no_key() {
        let (svc, _dir) = with_fake_bus("echo 'b false'");
        assert!(svc.get("store-a").unwrap().is_none());
    }

    #[test]
    fn a_silent_miss_when_the_lock_state_cannot_be_read_is_still_no_key() {
        // custody refuses to make a key for an existing encrypted store, so this only costs a less specific message
        for body in ["echo 'busctl: boom' >&2; exit 1", "echo 'something else'"] {
            let (svc, _dir) = with_fake_bus(body);
            assert!(svc.get("store-a").unwrap().is_none(), "{body}");
        }
    }

    #[test]
    fn clearing_on_a_locked_keyring_is_a_locked_error_not_a_quiet_success() {
        let (svc, _dir) = with_fake_bus("echo 'b true'");
        assert!(matches!(svc.delete("store-a"), Err(Error::Locked(_))));
        let (svc2, _dir2) = with_fake_bus("echo 'b false'");
        svc2.delete("store-a").unwrap();
    }

    /// A `busctl` for an unlocked collection whose `SearchItems` answers `found` (what it printed for KeePassXC, #2220).
    fn unlocked_with_search(found: &str) -> (SecretService, crate::store::test_dir::TestDir) {
        with_fake_bus(&format!(
            "case \"$*\" in *SearchItems*) echo '{found}';; *) echo 'b false';; esac"
        ))
    }

    #[test]
    fn a_clear_that_exits_silently_while_the_item_is_still_there_is_an_error_not_success() {
        // KeePassXC 2.7.10 (measured, #2220): `secret-tool clear` of an existing item exits 1 with no output and the
        // item stays, which looks exactly like clearing a missing one
        let (svc, _dir) =
            unlocked_with_search("aoao 1 \"/org/freedesktop/secrets/collection/k/1\" 0");
        let got = svc.delete("store-a");
        assert!(
            matches!(&got, Err(Error::Store(m)) if m.contains("still")),
            "{got:?}"
        );
        // a match that sits in a locked collection counts too
        let (svc, _dir) =
            unlocked_with_search("aoao 0 1 \"/org/freedesktop/secrets/collection/k/1\"");
        assert!(matches!(svc.delete("store-a"), Err(Error::Store(_))));
    }

    #[test]
    fn a_clear_that_exits_silently_with_nothing_left_is_a_missing_item_and_fine() {
        let (svc, _dir) = unlocked_with_search("aoao 0 0");
        svc.delete("store-a").unwrap();
    }

    #[test]
    fn a_clear_whose_leftover_cannot_be_read_stays_a_quiet_success_as_before() {
        for found in ["something else", ""] {
            let (svc, _dir) = unlocked_with_search(found);
            svc.delete("store-a").unwrap();
        }
    }

    /// What `dbus-send --print-reply` printed on Alpine against gnome-keyring (#563): a locked collection, a missing
    /// one, and a `SearchItems` reply with one item in the locked list.
    const SEND_LOCKED: &str = "echo 'method return time=1.2 sender=:1.1 -> destination=:1.8 serial=44 reply_serial=2'; echo '   variant       boolean true'";
    const SEND_UNLOCKED: &str = "echo 'method return time=1.2 sender=:1.1 -> destination=:1.8 serial=44 reply_serial=2'; echo '   variant       boolean false'";
    const SEND_GONE: &str = "echo \"Error org.freedesktop.DBus.Error.UnknownMethod: Object does not exist at path \u{201c}/org/freedesktop/secrets/collection/login\u{201d}\" >&2; exit 1";

    /// A silent miss from `secret-tool` on a box with no `busctl` (Alpine, minimal containers) and a `dbus-send` with
    /// the given body. The `PATH` holds only the stand-ins, so a real `busctl` of the host is never found.
    fn without_busctl(send_body: &str) -> (SecretService, crate::store::test_dir::TestDir) {
        let (mut svc, dir) = with_fake("exit 1", CALL_LIMIT);
        install_tool(&dir, "dbus-send", send_body);
        svc.path = Some(dir.as_os_str().to_os_string());
        (svc, dir)
    }

    #[test]
    fn without_busctl_a_silent_miss_on_a_locked_keyring_is_a_locked_error_and_so_is_a_revoke() {
        let (svc, _dir) = without_busctl(SEND_LOCKED);
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("locked") && m.contains("no new key")),
            "{got:?}"
        );
        assert!(matches!(svc.delete("store-a"), Err(Error::Locked(_))));
    }

    #[test]
    fn without_busctl_a_missing_collection_is_a_locked_error_too() {
        let (svc, _dir) = without_busctl(SEND_GONE);
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Locked(m)) if m.contains("no default collection")),
            "{got:?}"
        );
    }

    #[test]
    fn without_busctl_an_unlocked_keyring_is_still_a_miss_and_a_clear_of_nothing_is_fine() {
        let body = format!(
            "case \"$*\" in *SearchItems*) echo 'method return'; echo '   array ['; echo '   ]'; echo '   array ['; echo '   ]';; *) {SEND_UNLOCKED};; esac"
        );
        let (svc, _dir) = without_busctl(&body);
        assert!(svc.get("store-a").unwrap().is_none());
        svc.delete("store-a").unwrap();
    }

    #[test]
    fn without_busctl_a_clear_that_leaves_the_item_is_an_error_not_success() {
        let item = "echo '      object path \"/org/freedesktop/secrets/collection/k/1\"'";
        for (unlocked, locked) in [(item, "true"), ("true", item)] {
            let body = format!(
                "case \"$*\" in *SearchItems*) echo \"$*\" > \"$0.search\"; echo 'method return'; echo '   array ['; {unlocked}; echo '   ]'; echo '   array ['; {locked}; echo '   ]';; *) {SEND_UNLOCKED};; esac"
            );
            let (svc, dir) = without_busctl(&body);
            let got = svc.delete("store-a");
            assert!(
                matches!(&got, Err(Error::Store(m)) if m.contains("still")),
                "{got:?}"
            );
            let asked = std::fs::read_to_string(dir.join("dbus-send.search")).unwrap();
            assert!(
                asked.contains("dict:string:string:service,klatch-unit,name,store-a"),
                "{asked}"
            );
        }
    }

    #[test]
    fn a_dbus_send_reply_that_is_not_understood_leaves_the_miss_a_miss() {
        for body in ["echo 'boom' >&2; exit 1", "echo 'something else'"] {
            let (svc, _dir) = without_busctl(body);
            assert!(svc.get("store-a").unwrap().is_none(), "{body}");
            svc.delete("store-a").unwrap();
        }
    }

    #[test]
    fn dbus_send_is_not_asked_when_busctl_answers_or_hangs() {
        for (bus, limit) in [("echo 'b false'", CALL_LIMIT), ("sleep 30", HANG_LIMIT)] {
            let (svc, dir) = with_fake("exit 1", limit);
            install_busctl(&dir, bus);
            install_tool(&dir, "dbus-send", "touch \"$0.ran\"");
            assert!(svc.get("store-a").unwrap().is_none(), "{bus}");
            assert!(!dir.join("dbus-send.ran").exists(), "{bus}");
        }
    }

    #[test]
    fn a_key_found_is_returned_without_asking_whether_the_keyring_is_locked() {
        let body = format!("echo {}", hex(&[7; KEY_LEN]).as_str());
        let (svc, dir) = with_fake(&body, CALL_LIMIT);
        install_busctl(&dir, "touch \"$0.ran\"");
        assert_eq!(svc.get("store-a").unwrap().unwrap().expose(), &[7; KEY_LEN]);
        assert!(!dir.join("busctl.ran").exists());
    }

    /// Detect against the stand-ins in `path`.
    fn detect_fake(path: std::ffi::OsString) -> Option<SecretService> {
        SecretService {
            service: "klatch-unit".into(),
            path: Some(path),
            limit: CALL_LIMIT,
            prefetched: Default::default(),
        }
        .probe("store-a")
    }

    fn with_fake(body: &str, limit: Duration) -> (SecretService, crate::store::test_dir::TestDir) {
        let (path, dir) = fake(body);
        let svc = SecretService {
            service: "klatch-unit".into(),
            path: Some(path),
            limit,
            prefetched: Default::default(),
        };
        (svc, dir)
    }

    #[test]
    fn a_call_that_never_answers_is_ended_and_reported_not_waited_for() {
        let (svc, _dir) = with_fake("sleep 30", Duration::from_millis(300));
        let started = Instant::now();
        let got = svc.get("store-a");
        // the point is that the 30 s hang was not waited for; the bound is well below that but leaves a loaded machine
        // room for process starts that take seconds (#1489)
        assert!(started.elapsed() < Duration::from_secs(25));
        assert!(
            matches!(&got, Err(Error::Store(m)) if m.contains("did not answer")),
            "{got:?}"
        );
        assert!(svc.put("store-a", &Key::from_bytes([1; KEY_LEN])).is_err());
    }

    #[test]
    fn a_service_that_complains_is_not_detected_and_a_silent_miss_is() {
        let (path, _d1) = fake("echo 'Could not connect' >&2; exit 1");
        assert!(detect_fake(path).is_none());
        let (path, d2) = fake("exit 1");
        install_busctl(&d2, "echo 'b false'");
        assert!(
            detect_fake(path).is_some(),
            "a lookup that finds nothing is a service that answers"
        );
    }

    /// A `secret-tool` that counts its calls in a file beside it and answers `body`.
    fn counting(body: &str) -> (std::ffi::OsString, crate::store::test_dir::TestDir) {
        let (path, dir) = fake(&format!("echo x >> \"$(dirname \"$0\")/calls\"\n{body}"));
        install_busctl(&dir, "echo 'b false'");
        (path, dir)
    }

    fn calls(dir: &std::path::Path) -> usize {
        std::fs::read_to_string(dir.join("calls")).map_or(0, |s| s.lines().count())
    }

    #[test]
    fn detecting_and_the_first_read_of_the_key_cost_one_call_not_two() {
        let (path, dir) = counting(&format!("echo {}", hex(&[5; KEY_LEN]).as_str()));
        let svc = detect_fake(path).unwrap();
        assert_eq!(calls(&dir), 1, "detect alone");
        assert_eq!(svc.get("store-a").unwrap().unwrap().expose(), &[5; KEY_LEN]);
        assert_eq!(calls(&dir), 1, "the first get reuses what detect read");
        assert_eq!(svc.get("store-a").unwrap().unwrap().expose(), &[5; KEY_LEN]);
        assert_eq!(calls(&dir), 2, "a second get asks again: never a stale key");
    }

    #[test]
    fn a_put_or_delete_after_detecting_never_leaves_the_early_read_to_be_served_stale() {
        let (path, dir) = counting("exit 1");
        let svc = detect_fake(path).unwrap();
        let _ = svc.put("store-a", &Key::from_bytes([1; KEY_LEN]));
        svc.get("store-a").unwrap();
        assert_eq!(calls(&dir), 3, "detect, put, then a fresh get");
        let (path, dir2) = counting("exit 1");
        let svc = detect_fake(path).unwrap();
        svc.delete("store-a").unwrap();
        svc.get("store-a").unwrap();
        assert_eq!(calls(&dir2), 3, "detect, clear, then a fresh get");
    }

    #[test]
    fn the_read_made_while_detecting_serves_only_the_key_name_it_asked_for() {
        let (path, dir) = counting(&format!("echo {}", hex(&[5; KEY_LEN]).as_str()));
        let svc = detect_fake(path).unwrap();
        svc.get("store-b").unwrap();
        assert_eq!(calls(&dir), 2);
    }

    #[test]
    fn a_miss_and_a_locked_keyring_seen_while_detecting_are_handed_on_as_they_were() {
        let (path, dir) = counting("exit 1");
        let svc = detect_fake(path).unwrap();
        assert!(svc.get("store-a").unwrap().is_none());
        assert_eq!(calls(&dir), 1);
        let (path, dir2) = counting("exit 1");
        install_busctl(&dir2, "echo 'b true'");
        let svc = detect_fake(path).unwrap();
        assert!(matches!(svc.get("store-a"), Err(Error::Locked(_))));
    }

    #[test]
    fn a_failure_to_reach_the_service_is_an_error_not_a_missing_key() {
        let (svc, _dir) = with_fake("echo 'Cannot connect' >&2; exit 1", CALL_LIMIT);
        assert!(matches!(svc.get("store-a"), Err(Error::Store(_))));
        assert!(matches!(svc.delete("store-a"), Err(Error::Store(_))));
    }

    #[test]
    fn an_item_that_exists_with_an_empty_secret_is_a_bad_key_not_no_key() {
        // KWallet killed with SIGKILL keeps the item and loses its secret (measured, #2221): `lookup` exits 0 and
        // prints nothing. Reading that as "no key" would let a command make a second key for an existing store.
        let (svc, _dir) = with_fake("exit 0", CALL_LIMIT);
        let got = svc.get("store-a");
        assert!(
            matches!(&got, Err(Error::Bad(m)) if m.contains("empty") && m.contains("store-a")),
            "{got:?}"
        );
        // a hit that is not empty but is not a key stays the error it was
        let (svc, _dir) = with_fake("echo abcd", CALL_LIMIT);
        assert!(matches!(svc.get("store-a"), Err(Error::Bad(_))));
    }

    #[test]
    fn a_missing_item_is_none_and_clearing_it_is_fine() {
        let (svc, _dir) = with_fake("exit 1", CALL_LIMIT);
        assert!(svc.get("store-a").unwrap().is_none());
        svc.delete("store-a").unwrap();
    }

    #[test]
    fn the_stand_in_tools_of_two_tests_are_one_executable_so_a_new_script_is_not_started_for_each()
    {
        // On macOS the first start of each new executable file costs about 150 ms, and under load those starts queue
        // for seconds, so every test that wrote its own script took 3 to 8 s (#1353). The stand-ins are links to one
        // shared script that reads its body from a file beside the link, so only that one script is ever new.
        let (_p1, d1) = fake("exit 1");
        install_busctl(&d1, "echo 'b false'");
        let (_p2, d2) = fake("exit 2");
        install_busctl(&d2, "echo 'b true'");
        let id = |p: std::path::PathBuf| std::fs::canonicalize(p).unwrap();
        assert_eq!(id(d1.join("secret-tool")), id(d2.join("secret-tool")));
        assert_eq!(id(d1.join("busctl")), id(d2.join("busctl")));
        assert_eq!(id(d1.join("busctl")), id(d1.join("secret-tool")));
        // each one still does what its own test said
        let run = |d: &std::path::Path, tool: &str| {
            let o = std::process::Command::new("sh")
                .arg(d.join(tool))
                .output()
                .unwrap();
            (
                o.status.code(),
                String::from_utf8_lossy(&o.stdout).into_owned(),
            )
        };
        assert_eq!(run(&d1, "secret-tool"), (Some(1), String::new()));
        assert_eq!(run(&d2, "secret-tool"), (Some(2), String::new()));
        assert_eq!(run(&d1, "busctl"), (Some(0), "b false\n".into()));
        assert_eq!(run(&d2, "busctl"), (Some(0), "b true\n".into()));
    }

    // The survivors of the mutation run on this module (#1602, workflow run 47565632814), each pinned below.

    #[test]
    fn each_program_is_started_under_its_own_name() {
        assert_eq!(Program::SecretTool.name(), "secret-tool");
        assert_eq!(Program::Busctl.name(), "busctl");
        assert_eq!(Program::DbusSend.name(), "dbus-send");
    }

    #[test]
    fn an_error_names_the_program_that_failed() {
        // a PATH with neither program on it: the start fails and the message leads with the program's name
        let dir = crate::store::test_dir::TestDir::new("empty-path");
        let svc = SecretService {
            service: "klatch-unit".into(),
            path: Some(dir.as_os_str().to_os_string()),
            limit: CALL_LIMIT,
            prefetched: Default::default(),
        };
        for (tool, name) in [
            (Program::SecretTool, "secret-tool"),
            (Program::Busctl, "busctl"),
        ] {
            let got = svc.run_program(tool, &[], None);
            assert!(
                matches!(&got, Err(Error::Store(m)) if m.starts_with(&format!("{name}: "))),
                "{name}: {got:?}"
            );
        }
        // and a call ended at the limit says which program hung, in full
        for (tool, name) in [
            (Program::SecretTool, "secret-tool"),
            (Program::Busctl, "busctl"),
        ] {
            let (svc, dir) = with_fake("sleep 30", Duration::from_millis(300));
            install_busctl(&dir, "sleep 30");
            let got = svc.run_program(tool, &[], None);
            let want = format!(
                "{name} did not answer within 1 seconds; the keyring may be waiting for a dialog"
            );
            assert!(
                matches!(&got, Err(Error::Store(m)) if *m == want),
                "{got:?}"
            );
        }
    }

    #[test]
    fn a_call_is_over_its_limit_only_strictly_past_it() {
        let limit = Duration::from_secs(10);
        let one = Duration::from_nanos(1);
        assert!(!over_limit(Duration::ZERO, limit));
        assert!(!over_limit(limit - one, limit));
        assert!(
            !over_limit(limit, limit),
            "exactly at the limit is not a hang"
        );
        assert!(over_limit(limit + one, limit));
        assert!(!over_limit(Duration::ZERO, Duration::ZERO));
        assert!(over_limit(one, Duration::ZERO));
    }

    #[test]
    fn every_byte_value_survives_the_hex_form_in_either_case() {
        // the high nibble is shifted into place and the low one added to it: no digit pair may bleed into the other
        let all: Vec<u8> = (0..=255u8).collect();
        for chunk in all.chunks(KEY_LEN) {
            let mut b = [0u8; KEY_LEN];
            b[..chunk.len()].copy_from_slice(chunk);
            let lower = hex(&b);
            assert_eq!(unhex(lower.as_bytes()).unwrap().expose(), &b);
            assert_eq!(unhex(lower.to_uppercase().as_bytes()).unwrap().expose(), &b);
        }
        // bytes whose nibbles share set bits, and both orders of one pair
        let mut b = [0u8; KEY_LEN];
        b[..6].copy_from_slice(&[0xff, 0x7f, 0xf7, 0x1f, 0xf1, 0x3c]);
        assert_eq!(unhex(hex(&b).as_bytes()).unwrap().expose(), &b);
    }

    #[test]
    fn the_attributes_of_an_item_are_the_service_and_the_key_name() {
        let (svc, _dir) = with_fake("exit 1", CALL_LIMIT);
        assert_eq!(
            svc.attrs("store-a"),
            ["service", "klatch-unit", "name", "store-a"]
        );
        // and they are what secret-tool is given, for a read, a store and a clear alike
        let (svc, dir) = with_fake(
            "echo \"$*\" >> \"$(dirname \"$0\")/args\"\nexit 1",
            CALL_LIMIT,
        );
        let _ = svc.get("store-a");
        let _ = svc.put("store-b", &Key::from_bytes([1; KEY_LEN]));
        let _ = svc.delete("store-c");
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert_eq!(
            args.lines().collect::<Vec<_>>(),
            [
                "lookup service klatch-unit name store-a",
                "store --label klatch key service klatch-unit name store-b",
                "clear service klatch-unit name store-c",
            ]
        );
    }

    #[test]
    fn the_source_describes_itself_as_the_secret_service() {
        let (svc, _dir) = with_fake("exit 1", CALL_LIMIT);
        assert_eq!(svc.describe(), "secret-service");
    }

    #[test]
    fn a_clear_that_succeeds_is_a_success_whatever_else_is_said_or_found() {
        // exit 0 says the item is gone: noise on standard error does not turn that into a failure
        let (svc, _dir) = with_fake("echo 'warning: something' >&2; exit 0", CALL_LIMIT);
        svc.delete("store-a").unwrap();
        // and a success is not second-guessed: a keyring that reads as locked, or still lists the item, is never asked
        for bus in [
            "echo 'b true'",
            "case \"$*\" in *SearchItems*) echo 'aoao 1 \"/x\" 0';; *) echo 'b true';; esac",
        ] {
            let (svc, dir) = with_fake("exit 0", CALL_LIMIT);
            install_busctl(&dir, &format!("touch \"$0.ran\"\n{bus}"));
            svc.delete("store-a").unwrap();
            assert!(!dir.join("busctl.ran").exists(), "{bus}");
        }
    }
}

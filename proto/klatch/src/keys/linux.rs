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
/// The stand-in tools of the tests. They stay in this file, the one the program-start guard lists for `sh`.
#[cfg(test)]
mod stand_in {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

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
    pub(super) fn install_tool(dir: &std::path::Path, name: &str, body: &str) {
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

    /// What a stand-in does when started by `sh`: its exit code and standard output.
    pub(super) fn run_tool(dir: &std::path::Path, tool: &str) -> (Option<i32>, String) {
        let o = std::process::Command::new("sh")
            .arg(dir.join(tool))
            .output()
            .unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stdout).into_owned(),
        )
    }
}

#[cfg(test)]
mod survivor_tests;

#[cfg(test)]
mod tests;

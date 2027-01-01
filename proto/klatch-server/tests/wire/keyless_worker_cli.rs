//! A keyless worker through the `klatch` command line (#2853, slice two): the daemon holds the store key, the worker has
//! only its credential in a format 2 bundle and `KLATCH_SOCKET`, and its commands reach the store through the daemon. The
//! worker's own home holds no store and no key directory, and stays that way: nothing here lets the worker open `rooms.db`.
//! The `klatch` binary is the sibling of `klatch-server` in the target directory (a workspace test run builds both).

#![cfg(unix)]

use crate::orphan_guard;
use klatch::client::{Client, Identity};
use klatch::keys::{Bundle, Token};
use orphan_guard::Guarded;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

static N: AtomicU32 = AtomicU32::new(0);
use crate::ENV;

/// A throwaway store with a daemon, and a separate home for the worker. The directory is short because a socket path is.
pub(crate) struct World {
    dir: PathBuf,
    daemon: Child,
}

impl World {
    pub(crate) fn new() -> World {
        let dir = PathBuf::from(format!(
            "/tmp/kw{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["", "h", "s", "w"] {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(dir.join(sub))
                .unwrap();
        }
        let home = dir.join("h");
        let log = dir.join("err.log");
        let daemon = Command::new(env!("CARGO_BIN_EXE_klatch-server"))
            .args(["daemon", "--socket"])
            .arg(dir.join("s").join("d.sock"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("KLATCH_HOME", &home)
            .env("KLATCH_KEY_DIR", home.join("keys"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(std::fs::File::create(&log).unwrap()))
            .spawn()
            .guarded()
            .expect("start klatch-server");
        let w = World { dir, daemon };
        let until = Instant::now() + Duration::from_secs(30);
        while !std::fs::read_to_string(&log).is_ok_and(|l| l.contains("daemon listening on")) {
            assert!(
                Instant::now() < until,
                "the daemon never listened: {}",
                std::fs::read_to_string(&log).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        w
    }

    pub(crate) fn sock(&self) -> PathBuf {
        self.dir.join("s").join("d.sock")
    }

    pub(crate) fn worker_home(&self) -> PathBuf {
        self.dir.join("w")
    }

    /// Issue a credential for `member` in the daemon's store (the caller holds ENV), and write the keyless bundle for it
    /// in the worker's home.
    pub(crate) fn keyless_bundle(&self, member: &str) -> PathBuf {
        self.keyless_bundle_at(member, "public")
    }

    fn keyless_bundle_at(&self, member: &str, clearance: &str) -> PathBuf {
        let home = self.dir.join("h");
        unsafe {
            std::env::set_var("KLATCH_HOME", &home);
            std::env::set_var("KLATCH_KEY_DIR", home.join("keys"));
            std::env::remove_var("KLATCH_NAME");
            std::env::remove_var("KLATCH_IDENTITY_FILE");
        }
        let gateway = self.gateway();
        let spec = klatch::gateway::CredentialSpec {
            member,
            clearance,
            ttl: 3600,
            max_life: None,
            parent: None,
        };
        let token = gateway
            .admin_issue_credential(&launcher(), &spec)
            .unwrap()
            .to_text();
        let bundle = Bundle {
            member: member.to_string(),
            token: Token::parse(&token).unwrap(),
            store_key: None,
            label_keys: vec![],
        };
        let path = self.worker_home().join(format!("{member}.bundle"));
        bundle.write(&path).unwrap();
        path
    }

    pub(crate) fn gateway(&self) -> klatch::gateway::Gateway<klatch::store::SqliteStore> {
        let store =
            klatch::member::custody::open_store(&klatch::member::db_path().unwrap()).unwrap();
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll)
    }

    /// `klatch ARGS` as the worker: its own home (which holds no store), no key directory, the socket and the bundle.
    pub(crate) fn worker(&self, bundle: &Path, socket: bool, args: &[&str]) -> Output {
        let klatch = Path::new(env!("CARGO_BIN_EXE_klatch-server")).with_file_name("klatch");
        assert!(
            klatch.exists(),
            "{} is missing: build the klatch binary (cargo test --workspace builds it)",
            klatch.display()
        );
        let home = self.worker_home();
        let mut c = Command::new(klatch);
        c.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("KLATCH_HOME", home.join("store"))
            .env("KLATCH_KEY_DIR", home.join("no-keys"))
            .env("KLATCH_IDENTITY_FILE", bundle);
        if socket {
            c.env("KLATCH_SOCKET", self.sock());
        }
        c.stdin(Stdio::null()).output().unwrap()
    }

    /// A member that is not the worker, by a typed name, over the same daemon.
    pub(crate) fn peer(&self, name: &str) -> Client {
        Client::connect_socket(&self.sock(), &Identity::name(name)).unwrap()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.daemon.id() as libc::pid_t, libc::SIGKILL);
        }
        let _ = self.daemon.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) fn launcher() -> klatch::domain::Principal {
    klatch::domain::Principal::unattributed("launcher")
}

pub(crate) fn said(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// Every path under `dir`.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        out.push(e.path());
        if e.path().is_dir() {
            out.extend(files_under(&e.path()));
        }
    }
    out
}

#[test]
fn a_keyless_worker_posts_claims_and_reads_through_the_gateway_and_never_opens_the_store() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");

    let posted = w.worker(
        &bundle,
        true,
        &["post", "r", "hello", "from", "the", "worker"],
    );
    assert!(posted.status.success(), "{}", said(&posted));
    assert!(said(&posted).contains("posted #1"), "{}", said(&posted));
    let mut peer = w.peer("peer");
    peer.join("r").unwrap();
    let seen: Vec<_> = peer.read("r", true).unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        (seen[0].sender.as_str(), seen[0].body.as_str()),
        ("w-1", "hello from the worker")
    );
    assert_eq!(
        seen[0].attribution, "verified",
        "the credential made it verified"
    );

    let claimed = w.worker(&bundle, true, &["claim", "r", "src/a.rs", "--ttl", "120"]);
    assert!(claimed.status.success(), "{}", said(&claimed));
    assert!(
        said(&claimed).contains("claimed src/a.rs for 120s"),
        "{}",
        said(&claimed)
    );
    assert_eq!(peer.claim_owners("r").unwrap(), ["w-1"]);
    let who = w.worker(&bundle, true, &["who", "r", "--all"]);
    assert!(
        said(&who).contains("peer") && said(&who).contains("w-1"),
        "{}",
        said(&who)
    );
    let released = w.worker(&bundle, true, &["release", "r", "src/a.rs"]);
    assert_eq!(said(&released).trim(), "released src/a.rs");
    assert!(peer.claim_owners("r").unwrap().is_empty());

    peer.post(klatch::client::PostRequest::new("r", "ping"))
        .unwrap();
    let read = w.worker(&bundle, true, &["read", "r"]);
    assert!(
        read.status.success() && said(&read).contains("ping"),
        "{}",
        said(&read)
    );

    // a command the gateway client does not serve is refused, and does not fall back to the store
    let receipt = w.worker(&bundle, true, &["receipt", "r", "1"]);
    assert!(!receipt.status.success());
    assert!(
        said(&receipt).contains("not available through the gateway"),
        "{}",
        said(&receipt)
    );

    // the worker's home holds the bundle and nothing else: no store, no key, no database file
    let made: Vec<_> = files_under(&w.worker_home())
        .into_iter()
        .filter(|p| p != &bundle)
        .collect();
    assert!(made.is_empty(), "the worker made {made:?}");
}

#[test]
fn a_keyless_worker_joins_and_reads_the_board_and_claims_until_it_is_revoked() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");
    let ok = |args: &[&str]| {
        let out = w.worker(&bundle, true, args);
        assert!(out.status.success(), "{args:?}: {}", said(&out));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    assert_eq!(ok(&["join", "r"]), "w-1 joined r\n");
    ok(&["claim", "r", "src/a.rs", "--reason", "work"]);
    let claims = ok(&["claims", "r"]);
    assert!(claims.starts_with("src/a.rs\tw-1\t"), "{claims:?}");
    assert!(claims.contains("s left\twork"), "{claims:?}");
    let every = ok(&["claims"]);
    assert!(every.starts_with("[r]\nsrc/a.rs\t"), "{every:?}");
    assert!(ok(&["board", "r"]).starts_with("[board r]\n"));
    assert!(ok(&["board"]).starts_with("[r]\n[board r]\n"));

    // the wire `board` takes no `all`: refused, not silently the short board
    let all = w.worker(&bundle, true, &["board", "r", "--all"]);
    assert!(!all.status.success());
    assert!(
        said(&all).contains("board --all") && said(&all).contains("not available"),
        "{}",
        said(&all)
    );

    w.gateway()
        .admin_revoke_credential(&launcher(), "w-1")
        .unwrap();
    for args in [["join", "s"], ["board", "r"], ["claims", "r"]] {
        let out = w.worker(&bundle, true, &args);
        assert!(!out.status.success(), "{args:?}: {}", said(&out));
    }
}

#[test]
fn a_keyless_worker_sets_its_status_until_it_is_revoked() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");
    let mut peer = w.peer("peer");
    peer.join("r").unwrap();
    let mut status_of = |name: &str| {
        let members = peer.who("r").unwrap();
        members.into_iter().find(|m| m.name == name).unwrap().status
    };

    // the command as CONVENTIONS.md spells it (#3040); the session start text no longer teaches it (#3247)
    for text in ["available", "done"] {
        let out = w.worker(&bundle, true, &["--discover", "status", "r", text]);
        assert!(out.status.success(), "{}", said(&out));
        assert_eq!(said(&out), "status set\n");
        assert_eq!(status_of("w-1").as_deref(), Some(text));
    }
    assert_eq!(status_of("peer"), None, "only the caller's own status");

    w.gateway()
        .admin_revoke_credential(&launcher(), "w-1")
        .unwrap();
    let out = w.worker(&bundle, true, &["status", "r", "available"]);
    assert!(!out.status.success(), "{}", said(&out));
    assert_eq!(status_of("w-1").as_deref(), Some("done"));
    let made: Vec<_> = files_under(&w.worker_home())
        .into_iter()
        .filter(|p| p != &bundle)
        .collect();
    assert!(made.is_empty(), "the worker made {made:?}");
}

#[test]
fn a_revoked_credential_stops_a_keyless_worker_at_once_and_posts_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");
    assert!(
        w.worker(&bundle, true, &["post", "r", "one"])
            .status
            .success()
    );
    w.gateway()
        .admin_revoke_credential(&launcher(), "w-1")
        .unwrap();
    let again = w.worker(&bundle, true, &["post", "r", "two"]);
    assert!(!again.status.success(), "{}", said(&again));
    let mut peer = w.peer("peer");
    peer.join("r").unwrap();
    let bodies: Vec<_> = peer
        .read("r", true)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect();
    assert_eq!(bodies, ["one"]);
}

#[test]
fn a_keyless_worker_asks_answers_dms_and_reads_history_until_it_is_revoked() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");
    let ok = |args: &[&str]| {
        let out = w.worker(&bundle, true, args);
        assert!(out.status.success(), "{args:?}: {}", said(&out));
        said(&out)
    };

    let asked = ok(&["ask", "--ref", "ticket:o/r#4", "r", "which", "court?"]);
    assert!(asked.contains("asked #1 in r, 1 ref"), "{asked}");
    let mut peer = w.peer("peer");
    peer.join("r").unwrap();
    peer.post(klatch::client::PostRequest::new("r", "seeking: a year"))
        .unwrap();
    assert!(ok(&["answer", "r", "2", "2024"]).contains("answered #2 in r"));
    assert!(peer.claim_owners("r").unwrap().is_empty());
    let seen = ok(&["history", "r", "--since", "0"]);
    assert!(
        seen.contains("which court?") && seen.contains("answer to #2: 2024"),
        "{seen}"
    );
    assert!(ok(&["dm", "peer", "a", "private", "word"]).contains("dm.peer.w-1"));
    assert!(ok(&["ask", "--to", "peer", "and", "you?"]).contains("of peer"));
    assert!(ok(&["history", "dm.peer.w-1"]).contains("a private word"));
    let private = peer.history("dm.peer.w-1", None, None).unwrap();
    assert!(private.messages.iter().all(|m| m.attribution == "verified"));
    w.gateway()
        .admin_revoke_credential(&launcher(), "w-1")
        .unwrap();
    for args in [
        &["ask", "r", "again"][..],
        &["answer", "r", "1", "no"],
        &["dm", "peer", "no"],
        &["history", "r"],
    ] {
        let out = w.worker(&bundle, true, args);
        assert!(!out.status.success(), "{args:?}: {}", said(&out));
        assert!(!said(&out).contains("which court?"), "{}", said(&out));
    }
    let after = peer.history("r", None, None).unwrap();
    assert_eq!(after.messages.len(), 3, "a revoked worker posted nothing");
    let made: Vec<_> = files_under(&w.worker_home())
        .into_iter()
        .filter(|p| p != &bundle)
        .collect();
    assert!(made.is_empty(), "the worker made {made:?}");
}

#[test]
fn a_keyless_worker_asks_lists_answers_and_promotes_questions_until_it_is_revoked() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");
    let ok = |args: &[&str]| {
        let out = w.worker(&bundle, true, args);
        assert!(out.status.success(), "{args:?}: {}", said(&out));
        said(&out)
    };
    let mut peer = w.peer("peer");
    peer.join("r").unwrap();

    let asked = ok(&[
        "question", "--to", "peer", "--topic", "db", "r", "which", "index?",
    ]);
    assert!(asked.contains("asked question #1 in r"), "{asked}");
    let listed = ok(&["questions", "r"]);
    assert!(
        listed.contains("#1 w-1 ") && listed.contains(" to peer topic db: which index?"),
        "{listed}"
    );
    assert!(ok(&["questions"]).contains("[r]"));
    peer.post(klatch::client::PostRequest::new(
        "r",
        "question: what year?",
    ))
    .unwrap();
    assert!(ok(&["answer", "r", "2", "2024"]).contains("answered question #2 in r"));
    assert!(ok(&["ask", "--from-question", "1", "r"]).contains("asked #4 in r"));
    assert!(ok(&["questions", "--all", "r"]).contains("[promoted to ask #4]"));
    assert!(ok(&["question", "--dm", "peer", "a", "private", "one?"]).contains("dm.peer.w-1"));
    let history = peer.history("r", None, None).unwrap();
    assert!(history.messages.iter().all(|m| m.body != "a private one?"));
    assert_eq!(
        history.messages[3].body,
        "seeking: which index? (from question #1)"
    );
    assert_eq!(history.messages[0].attribution, "verified");

    w.gateway()
        .admin_revoke_credential(&launcher(), "w-1")
        .unwrap();
    for args in [
        &["question", "r", "again?"][..],
        &["question", "--dm", "peer", "no?"],
        &["questions", "r"],
        &["answer", "r", "1", "no"],
        &["ask", "--from-question", "1", "r"],
    ] {
        let out = w.worker(&bundle, true, args);
        assert!(!out.status.success(), "{args:?}: {}", said(&out));
        assert!(!said(&out).contains("which index?"), "{}", said(&out));
    }
    let after = peer.history("r", None, None).unwrap();
    assert_eq!(after.messages.len(), 4, "a revoked worker posted nothing");
    let made: Vec<_> = files_under(&w.worker_home())
        .into_iter()
        .filter(|p| p != &bundle)
        .collect();
    assert!(made.is_empty(), "the worker made {made:?}");
}

#[test]
fn a_keyless_worker_waits_for_a_post_and_a_revocation_ends_its_wait() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");
    let mut peer = w.peer("peer");
    peer.join("r").unwrap();
    let woken = std::thread::scope(|s| {
        let waiting = s.spawn(|| w.worker(&bundle, true, &["wait", "r", "--timeout", "60"]));
        std::thread::sleep(Duration::from_secs(2));
        peer.post(klatch::client::PostRequest::new("r", "wake up"))
            .unwrap();
        waiting.join().unwrap()
    });
    assert!(
        woken.status.success()
            && said(&woken).contains("[r 1 ")
            && said(&woken).contains("wake up"),
        "{}",
        said(&woken)
    );
    peer.post(klatch::client::PostRequest::new("r", "ask: filtered"))
        .unwrap();
    peer.post(klatch::client::PostRequest::new("r", "plain"))
        .unwrap();
    for args in [
        &["wait", "r", "--only", "ask:", "--timeout", "10"][..],
        &["wait", "r", "--from", "peer", "--peek", "--timeout", "0"],
    ] {
        let out = w.worker(&bundle, true, args);
        assert!(out.status.success(), "{args:?}: {}", said(&out));
    }
    let again = w.worker(&bundle, true, &["wait", "r:from=peer", "--timeout", "0"]);
    assert!(said(&again).contains("timeout"), "{}", said(&again));
    let unread = w.worker(&bundle, true, &["read", "r", "--peek"]);
    assert!(
        said(&unread).contains("ask: filtered") && said(&unread).contains("plain"),
        "filtered and peeking waits leave the messages unread: {}",
        said(&unread)
    );

    let started = Instant::now();
    let ended = std::thread::scope(|s| {
        let waiting = s.spawn(|| {
            let args = ["wait", "r", "--only", "after", "--timeout", "60"];
            w.worker(&bundle, true, &args)
        });
        std::thread::sleep(Duration::from_secs(2));
        w.gateway()
            .admin_revoke_credential(&launcher(), "w-1")
            .unwrap();
        peer.post(klatch::client::PostRequest::new("r", "after revocation"))
            .unwrap();
        waiting.join().unwrap()
    });
    assert!(!ended.status.success(), "{}", said(&ended));
    assert!(
        !said(&ended).contains("after revocation"),
        "{}",
        said(&ended)
    );
    assert!(
        said(&ended).contains("credential"),
        "the reason is said: {}",
        said(&ended)
    );
    assert!(started.elapsed() < Duration::from_secs(40));
}

#[test]
fn without_a_socket_a_keyless_worker_still_cannot_open_the_store() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");
    let read = w.worker(&bundle, false, &["read", "r"]);
    assert!(!read.status.success());
    assert!(
        said(&read).contains("no store key") && said(&read).contains("gateway"),
        "{}",
        said(&read)
    );
}

/// The label keys stay behind the gateway (#2853): a keyless worker cleared to a sealed label posts and reads it through
/// the daemon, holds no key of it, and loses it the moment the human lowers its clearance.
#[test]
fn a_keyless_worker_cleared_to_a_sealed_label_uses_it_through_the_gateway() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    // make the store and its key, then seal `private` as `klatch admin seal-label` does
    w.keyless_bundle("w-0");
    let db = klatch::member::db_path().unwrap();
    klatch::member::custody::ensure_label_key(&db, "private").unwrap();
    let admin = w.gateway();
    admin.use_label_keys(
        klatch::member::custody::label_ring(&db, &["private".to_string()]).unwrap(),
    );
    admin.admin_seal_label(&launcher(), "private").unwrap();
    admin.admin_set_cap(&launcher(), "private").unwrap();
    admin
        .admin_set_room_label(&launcher(), "vault", "private")
        .unwrap();
    let bundle = w.keyless_bundle_at("w-1", "private");
    let lower = w.keyless_bundle("w-2");

    let posted = w.worker(&bundle, true, &["post", "vault", "sealed", "words"]);
    assert!(posted.status.success(), "{}", said(&posted));
    let seen = w.worker(&bundle, true, &["history", "vault"]);
    assert!(said(&seen).contains("sealed words"), "{}", said(&seen));
    for args in [&["history", "vault"][..], &["read", "vault"]] {
        let out = w.worker(&lower, true, args);
        assert!(!said(&out).contains("sealed words"), "{}", said(&out));
    }
    w.gateway()
        .admin_set_clearance(&launcher(), "w-1", "public")
        .unwrap();
    let after = w.worker(&bundle, true, &["history", "vault"]);
    assert!(!said(&after).contains("sealed words"), "{}", said(&after));
}

/// `find` (#2853, owner decision 2026-12-17) gives a keyless worker what `history` gives it and no more: not another
/// pair's dm, not a sealed room above its clearance, nothing once revoked.
#[test]
fn a_keyless_worker_finds_only_what_it_may_read_until_it_is_revoked() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    w.keyless_bundle("w-0");
    let db = klatch::member::db_path().unwrap();
    klatch::member::custody::ensure_label_key(&db, "private").unwrap();
    let admin = w.gateway();
    admin.use_label_keys(
        klatch::member::custody::label_ring(&db, &["private".to_string()]).unwrap(),
    );
    admin.admin_seal_label(&launcher(), "private").unwrap();
    admin.admin_set_cap(&launcher(), "private").unwrap();
    admin
        .admin_set_room_label(&launcher(), "vault", "private")
        .unwrap();
    let cleared = w.keyless_bundle_at("w-1", "private");
    let lower = w.keyless_bundle("w-2");
    let second = w.keyless_bundle_at("w-3", "private");
    let ok = |bundle: &Path, args: &[&str]| {
        let out = w.worker(bundle, true, args);
        assert!(out.status.success(), "{args:?}: {}", said(&out));
        said(&out)
    };

    // ask as one member, answer as another, at the seq the ask was given
    let answered = |asker: &Path, answerer: &Path, room: &str, question: &str, answer: &str| {
        let asked = ok(asker, &["ask", room, question]);
        let seq = asked.split('#').nth(1).unwrap().split(' ').next().unwrap();
        ok(answerer, &["answer", room, seq, answer]);
    };
    answered(
        &cleared,
        &second,
        "vault",
        "which sealed widget",
        "sealed-answer",
    );
    answered(&cleared, &lower, "r", "which open widget", "open-answer");
    let (mut a, mut b) = (w.peer("a"), w.peer("b"));
    a.post(klatch::client::PostRequest::new("meet", "hi"))
        .unwrap();
    b.post(klatch::client::PostRequest::new("meet", "hi"))
        .unwrap();
    let (dm, asked, _) = a.dm("b", "seeking: which dm widget", None).unwrap();
    let reply = format!("answer to #{asked}: dm-answer");
    b.post(klatch::client::PostRequest::new(&dm, &reply))
        .unwrap();

    let found = ok(&cleared, &["find", "vault", "which", "sealed", "widget"]);
    assert!(found.contains("=> sealed-answer"), "{found}");
    assert!(found.contains("data from other agents"), "{found}");
    assert!(ok(&lower, &["find", "r", "open widget"]).contains("=> open-answer"));
    for (bundle, room, text) in [
        (&lower, "vault", "sealed widget"),
        (&lower, &*dm, "dm widget"),
        (&cleared, &*dm, "dm widget"),
    ] {
        let found = w.worker(bundle, true, &["find", room, text]);
        let history = w.worker(bundle, true, &["history", room]);
        assert!(!found.status.success(), "{room}: {}", said(&found));
        assert!(!history.status.success(), "{room}: {}", said(&history));
        assert!(!said(&found).contains("-answer"), "{}", said(&found));
    }

    w.gateway()
        .admin_set_clearance(&launcher(), "w-1", "public")
        .unwrap();
    let after = w.worker(&cleared, true, &["find", "vault", "sealed widget"]);
    assert!(!said(&after).contains("sealed-answer"), "{}", said(&after));
    w.gateway()
        .admin_revoke_credential(&launcher(), "w-2")
        .unwrap();
    let revoked = w.worker(&lower, true, &["find", "r", "open widget"]);
    assert!(!revoked.status.success(), "{}", said(&revoked));
    assert!(
        !said(&revoked).contains("open-answer"),
        "{}",
        said(&revoked)
    );
}

/// `klatch hook ARGS` as the worker, with `input` on standard input.
fn hook(w: &World, bundle: &Path, event: &str, extra: &[&str], input: &str) -> Output {
    let klatch = Path::new(env!("CARGO_BIN_EXE_klatch-server")).with_file_name("klatch");
    let home = w.worker_home();
    let mut child = Command::new(klatch)
        .args(["hook", "--event", event])
        .args(extra)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("KLATCH_HOME", home.join("store"))
        .env("KLATCH_KEY_DIR", home.join("no-keys"))
        .env("KLATCH_IDENTITY_FILE", bundle)
        .env("KLATCH_SOCKET", w.sock())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

#[test]
fn a_keyless_workers_hooks_run_through_the_gateway() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let bundle = w.keyless_bundle("w-1");

    let started = hook(&w, &bundle, "SessionStart", &[], r#"{"source":"startup"}"#);
    assert!(started.status.success(), "{}", said(&started));
    assert!(
        said(&started).contains("lobby as w-1"),
        "{}",
        said(&started)
    );

    let mut peer = w.peer("peer");
    peer.join("lobby").unwrap();
    peer.post(klatch::client::PostRequest::new("lobby", "HOOKNEWS @w-1"))
        .unwrap();
    peer.claim(klatch::client::ClaimRequest::new("lobby", "/w/a.rs"))
        .unwrap();

    let prompted = hook(&w, &bundle, "UserPromptSubmit", &[], "{}");
    assert!(prompted.status.success(), "{}", said(&prompted));
    assert!(said(&prompted).contains("HOOKNEWS"), "{}", said(&prompted));

    let edit = r#"{"tool_name":"Edit","tool_input":{"file_path":"/w/a.rs"},"cwd":"/w"}"#;
    let blocked = hook(&w, &bundle, "PreToolUse", &[], edit);
    assert_eq!(blocked.status.code(), Some(2), "{}", said(&blocked));
    assert!(said(&blocked).contains("peer"), "{}", said(&blocked));

    let stopped = hook(
        &w,
        &bundle,
        "Stop",
        &["--stop-warn"],
        r#"{"background_tasks":[{"type":"shell"}]}"#,
    );
    assert!(stopped.status.success(), "{}", said(&stopped));
    assert!(said(&stopped).contains("background"), "{}", said(&stopped));
    // the pre-finish lines (#3324): numbers only, never what the peer wrote
    let owed = "mentions of you with no reply: lobby #";
    assert!(said(&stopped).contains(owed), "{}", said(&stopped));
    assert!(!said(&stopped).contains("HOOKNEWS"), "{}", said(&stopped));
    // what the CLI's retry against an older daemon relies on (#3370): an unknown param is `invalid_params`
    let mut own = w.peer("probe");
    let refused = own.hook(serde_json::json!({"event": "Stop", "from_the_future": true}));
    assert!(
        matches!(&refused, Err(klatch::client::Error::Api(a)) if a.code == "invalid_params"),
        "{refused:?}"
    );
    let unasked = hook(&w, &bundle, "Stop", &[], "{}");
    assert!(unasked.status.success(), "{}", said(&unasked));
    assert!(!said(&unasked).contains(owed), "{}", said(&unasked));
    assert!(
        files_under(&w.worker_home().join("store")).is_empty()
            && files_under(&w.worker_home().join("no-keys")).is_empty()
    );

    w.gateway()
        .admin_revoke_credential(&launcher(), "w-1")
        .unwrap();
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "SessionEnd",
    ] {
        let after = hook(&w, &bundle, event, &[], edit);
        assert_eq!(after.status.code(), Some(0), "{event}: {}", said(&after));
        assert!(!said(&after).contains("HOOKNEWS"), "{}", said(&after));
        if event != "SessionEnd" {
            assert!(
                said(&after).contains("gateway"),
                "{event}: {}",
                said(&after)
            );
        }
    }
}

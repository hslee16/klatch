use super::stand_in::{install_tool, run_tool};
use super::*;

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
fn a_call_that_hangs_on_a_locked_keyring_is_a_locked_error_not_a_service_that_does_not_answer() {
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
    let (svc, _dir) = unlocked_with_search("aoao 1 \"/org/freedesktop/secrets/collection/k/1\" 0");
    let got = svc.delete("store-a");
    assert!(
        matches!(&got, Err(Error::Store(m)) if m.contains("still")),
        "{got:?}"
    );
    // a match that sits in a locked collection counts too
    let (svc, _dir) = unlocked_with_search("aoao 0 1 \"/org/freedesktop/secrets/collection/k/1\"");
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
fn the_stand_in_tools_of_two_tests_are_one_executable_so_a_new_script_is_not_started_for_each() {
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
    assert_eq!(run_tool(&d1, "secret-tool"), (Some(1), String::new()));
    assert_eq!(run_tool(&d2, "secret-tool"), (Some(2), String::new()));
    assert_eq!(run_tool(&d1, "busctl"), (Some(0), "b false\n".into()));
    assert_eq!(run_tool(&d2, "busctl"), (Some(0), "b true\n".into()));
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

//! The store integrity check against stores the real binary made and then tampered with.

use super::*;

/// A world with one room of three messages, made by the real binary.
fn world_with_messages() -> World {
    let w = World::new(&crate::find_plain_binary().expect("the klatch binary"));
    for i in 1..=3 {
        w.ok("alice", &["post", "lobby", &format!("message {i}")])
            .unwrap();
    }
    w
}

/// Run `sql` against the world's store with its key, the only way in.
fn tamper(w: &World, sql: &str) {
    use klatch::keys::{FileKeys, KeySource, store_key_name};
    let key = FileKeys::new(&w.home.join("keys"))
        .get(&store_key_name(&w.home))
        .unwrap()
        .unwrap();
    let c = rusqlite::Connection::open(w.home.join("rooms.db")).unwrap();
    c.pragma_update(None, "key", key.sqlcipher_pragma().as_str())
        .unwrap();
    c.execute_batch(sql).unwrap();
}

#[test]
fn a_world_with_no_store_passes() {
    let w = World::new(&PathBuf::from("unused"));
    assert_eq!(w.check_integrity(), Ok(()));
}

#[test]
fn a_store_made_by_the_binary_passes() {
    assert_eq!(world_with_messages().check_integrity(), Ok(()));
}

#[test]
fn a_missing_seq_fails_the_check() {
    let w = world_with_messages();
    tamper(&w, "DELETE FROM messages WHERE seq=2");
    let e = w.check_integrity().unwrap_err();
    assert!(e.contains("seq of room lobby"), "{e}");
}

#[test]
fn a_tombstone_with_no_archive_fails_the_check() {
    let w = world_with_messages();
    tamper(&w, "UPDATE messages SET kind='archived' WHERE seq=1");
    let e = w.check_integrity().unwrap_err();
    assert!(e.contains("tombstone lobby#1"), "{e}");
}

#[test]
fn a_scenario_that_damages_the_store_on_purpose_is_not_failed_for_it() {
    let w = world_with_messages();
    tamper(&w, "DELETE FROM messages WHERE seq=2");
    w.expect_damage("test");
    assert_eq!(w.check_integrity(), Ok(()));
}

#[test]
fn a_store_whose_key_is_gone_cannot_be_examined_and_fails() {
    let w = world_with_messages();
    std::fs::remove_dir_all(w.home.join("keys")).unwrap();
    assert!(w.check_integrity().is_err());
}

#[test]
fn a_keyless_worker_works_through_the_worlds_own_daemon_which_ends_with_the_world() {
    let w = World::new(&crate::find_binary().expect("the klatch binary"));
    w.set_clock(1_800_000_000);
    let bundle = w
        .issue_keyless_worker("w-k", "internal", (60, None))
        .expect("issue");
    let text = std::fs::read_to_string(&bundle).unwrap();
    assert!(
        !text.lines().any(|l| l.starts_with("store ")),
        "the bundle holds the store key"
    );
    let posted = w.as_worker(&bundle, &["post", "r", "one"]);
    assert!(posted.ok, "{}", posted.stderr);
    // the daemon reads the world's clock at every call
    w.advance(120);
    let late = w.as_worker(&bundle, &["post", "r", "two"]);
    assert!(late.stderr.contains("expired"), "{}", late.stderr);
    let pid = w.daemon_pid().expect("a daemon is running") as libc::pid_t;
    drop(w);
    // SAFETY: signal 0 only asks whether the process is there
    assert_ne!(
        unsafe { libc::kill(pid, 0) },
        0,
        "the daemon outlived the world"
    );
}

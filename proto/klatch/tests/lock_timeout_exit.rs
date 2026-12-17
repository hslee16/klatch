//! #2972: a command that gives up on a locked store exits 5 (DESIGN 8.3 and 8.8), so a caller can tell a lock that is
//! worth retrying from a real failure. A hook still exits 0. Every test uses a home of its own.
#![cfg(unix)]
mod common;

use common::*;
use klatch::keys::{FileKeys, KeySource};

/// Another writer on the store of `h`: a connection holding the write lock until it is dropped.
fn writer(h: &Home) -> rusqlite::Connection {
    let key = FileKeys::new(&h.0.join("keys"))
        .get(&klatch::keys::store_key_name(&h.0))
        .unwrap()
        .expect("the binary made a key");
    let conn = rusqlite::Connection::open(h.0.join("rooms.db")).unwrap();
    conn.pragma_update(None, "key", key.sqlcipher_pragma().as_str())
        .unwrap();
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    conn
}

#[test]
fn a_command_that_gives_up_on_a_locked_store_exits_5() {
    let h = Home::new();
    h.ok("ann", &["join", "r"]);
    let held = writer(&h);
    let out = h.run("ann", &["post", "r", "hello"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(5), "{err}");
    assert_has(&err, &["Error: database is locked"]);
    drop(held);
    h.ok("ann", &["post", "r", "hello"]);
}

#[test]
fn a_hook_on_a_locked_store_still_exits_0() {
    let h = Home::new();
    h.ok("ann", &["join", "r"]);
    let _held = writer(&h);
    let out = h.run("ann", &["hook", "--event", "SessionStart"]);
    assert_eq!(out.status.code(), Some(0));
    assert_has(
        &String::from_utf8_lossy(&out.stdout),
        &["could not be opened or read"],
    );
}

#[test]
fn other_failures_keep_their_exit_codes() {
    let h = Home::new();
    h.ok("ann", &["join", "r"]);
    let usage = h.run("ann", &["post", "--no-such-flag"]);
    assert_eq!(usage.status.code(), Some(2));
    let failed = h.run("ann", &["post", "bad room!", "hello"]);
    assert_eq!(failed.status.code(), Some(1));
}

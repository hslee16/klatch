//! The posting calls through the shared gateway (#1228): each copies its arguments to the owner thread, runs the same
//! call there, returns the owner's answer or refusal, and moves the posts count.

use super::shared::SharedGateway;
use crate::domain::{AskRef, Error, Principal};
use crate::gateway::areas::*;
use crate::gateway::{AllowAll, Gateway, Transport};
use crate::store::SqliteStore;
use crate::store::test_dir::temp_db;

fn member(gw: &SharedGateway, name: &str) -> impl Transport + Send + 'static {
    gw.transport(Principal::verified(name))
}

fn open(tag: &str) -> (SharedGateway, crate::store::test_dir::TempDb) {
    let db = temp_db(tag);
    let path = db.to_path_buf();
    let gw = SharedGateway::spawn(move || {
        let store = SqliteStore::open(&path, &crate::store::insecure_test_key())?;
        Ok(Gateway::new(store, crate::gateway::SystemClock, AllowAll))
    })
    .unwrap();
    (gw, db)
}

#[test]
fn a_direct_message_reaches_the_peer_and_a_bad_target_is_refused() {
    let (gw, _db) = open("shared-dm");
    let (a, b) = (member(&gw, "alice"), member(&gw, "bob"));
    let (room, posted) = a.dm("bob", "hello bob", None).unwrap();
    assert_eq!(posted.seq, 1);
    let got = b.read(&room, true).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].body, "hello bob");
    let (_, again) = a.dm("bob", "second", Some("public")).unwrap_or_else(|e| {
        // a label the room does not allow is the owner's refusal, not a panic
        assert!(
            matches!(e, Error::Invalid(_) | Error::Refused { .. }),
            "{e:?}"
        );
        (String::new(), posted.clone())
    });
    assert!(again.seq >= 1);
    assert!(matches!(a.dm("alice", "me", None), Err(Error::Invalid(_))));
}

#[test]
fn a_labeled_post_and_a_plain_one_are_stored_and_an_unknown_label_is_refused() {
    let (gw, _db) = open("shared-labeled");
    let a = member(&gw, "alice");
    a.join("r").unwrap();
    assert_eq!(a.post_labeled("r", "one", None).unwrap().seq, 1);
    assert_eq!(a.post("r", "two").unwrap().seq, 2);
    let bad = a.post_labeled("r", "three", Some("no-such-label"));
    assert!(bad.is_err(), "an unknown label is the owner's refusal");
}

#[test]
fn a_scoped_ask_and_an_ask_with_refs_carry_scope_and_refs_through() {
    let (gw, _db) = open("shared-ask");
    let (a, b) = (member(&gw, "alice"), member(&gw, "bob"));
    a.join("r").unwrap();
    b.join("r").unwrap();
    assert!(a.post_scoped("r", "not an ask", "scope").is_err());
    let refs = [AskRef {
        kind: "pr".into(),
        value: "o/r#1".into(),
        ..Default::default()
    }];
    let seq = a
        .post_ask("r", "seeking: a thing", (None, &refs))
        .unwrap()
        .seq;
    let seen = b.read("r", false).unwrap();
    let m = seen.iter().find(|m| m.seq == seq).unwrap();
    assert_eq!(m.refs, refs.to_vec());
    let bad = [AskRef {
        kind: "BAD KIND".into(),
        value: "v".into(),
        ..Default::default()
    }];
    assert!(a.post_ask("r", "seeking: x", (None, &bad)).is_err());
}

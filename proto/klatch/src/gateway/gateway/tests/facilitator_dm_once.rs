//! A facilitator's one need-info message per ask holds when two of its direct messages start at the same moment
//! (#2517): the look at the earlier need-info, the pair record, the post and the audit rows are one write transaction,
//! so the second sees the first. Every test uses a store on disk with its own connection per sender.

use super::*;
use crate::store::{SqliteStore, insecure_test_key, test_dir};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(30);
const FIRST: &str = "need-info #1: which-repo";
const BODY: &str = "need-info #2: which-repo";

fn fac() -> Principal {
    Principal::unattributed("fac")
}

fn open_on(path: PathBuf) -> Gateway<SpyStore> {
    let store = SqliteStore::open_with_timeout(&path, &insecure_test_key(), WAIT).unwrap();
    Gateway::new(SpyStore::over(store), FixedClock(1_000), AllowAll)
}

/// alice's two asks are open in the lobby, `fac` is the facilitator and has sent the need-info for the first: the
/// room exists, so the second send holds no lock of its own until the fix.
fn waiting(name: &str) -> (Gateway<SpyStore>, test_dir::TempDb) {
    let path = test_dir::temp_db(name);
    let g = open_on(path.to_path_buf());
    g.join(&alice(), "lobby").unwrap();
    g.post(&alice(), "lobby", "seeking: help with the login flow")
        .unwrap();
    g.post(&alice(), "lobby", "seeking: help with the deploy")
        .unwrap();
    g.admin_set_facilitator(&admin(), "fac", true).unwrap();
    g.join(&fac(), "lobby").unwrap();
    g.dm(&fac(), "alice", FIRST, None).unwrap();
    (g, path)
}

/// What `dm` returned.
type Sent = Result<(String, Posted)>;

enum Other {
    Ready,
    Done,
}

/// How long the first send waits for the second to finish before it goes on: a second that is waiting for the write
/// lock cannot finish, so it is given up on after this.
const GRACE: Duration = Duration::from_secs(1);

/// Run the first send and, when it is about to post, a second send on its own connection. The first goes on once the
/// second has finished or waited `GRACE`. Returns what the second got.
fn race(g: &Gateway<SpyStore>, path: PathBuf) -> (Sent, Sent) {
    let (tell, heard) = mpsc::channel();
    let (go, start) = mpsc::channel::<()>();
    let other = std::thread::spawn(move || {
        let g = open_on(path);
        tell.send(Other::Ready).unwrap();
        start.recv_timeout(WAIT).unwrap();
        let out = g.dm(&fac(), "alice", BODY, None);
        let _ = tell.send(Other::Done);
        out
    });
    assert!(matches!(heard.recv_timeout(WAIT), Ok(Other::Ready)));
    *g.store.before_post.borrow_mut() = Some(Box::new(move || {
        go.send(()).unwrap();
        let _ = heard.recv_timeout(GRACE);
    }));
    let first = g.dm(&fac(), "alice", BODY, None);
    assert!(
        g.store.before_post.borrow().is_none(),
        "the first send posted"
    );
    (first, other.join().unwrap())
}

#[test]
fn two_need_info_messages_at_once_send_and_audit_one() {
    let (g, path) = waiting("facilitator-dm-once");
    let (first, second) = race(&g, path.to_path_buf());
    assert!(first.is_ok(), "{first:?}");
    assert!(
        matches!(&second, Err(Error::Refused { rule, .. }) if rule == "facilitator"),
        "{second:?}"
    );
    let room = first.unwrap().0;
    let sent = g.store.tail(&room, 0, 10).unwrap();
    let second_asks = sent.iter().filter(|m| m.body == BODY).count();
    assert_eq!(
        second_asks, 1,
        "{second_asks} need-info messages for the ask"
    );
    let log = g.admin_audit(&admin(), 50).unwrap();
    let rows = log.iter().filter(|l| l.action == "facilitator-dm").count();
    assert_eq!(rows, 2, "one audit row per need-info sent");
}

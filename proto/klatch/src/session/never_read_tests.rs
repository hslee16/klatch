//! The never-read count through the shared gateway's backend (#1415): `SharedBackend::first_post_unread` sends the call to
//! the owner thread as the caller, and gives the same answer the gateway gives in the calling thread. Also the default of
//! `Backend::note_forwarded_ignored` (#1649).

use super::methods::Call;
use super::{Backend, Session, SessionConfig};
use crate::domain::{Principal, Result};
use crate::gateway::{AllowAll, Batch, Gateway, SharedGateway, Subscription, SystemClock};
use crate::protocol::ServerFrame;
use crate::store::SqliteStore;
use crate::store::test_dir::{TempDb, temp_db};
use serde_json::json;

fn shared(tag: &str) -> (SharedGateway, TempDb) {
    let db = temp_db(tag);
    let path = db.to_path_buf();
    let gw = SharedGateway::spawn(move || {
        let store = SqliteStore::open(&path, &crate::store::insecure_test_key())?;
        Ok(Gateway::new(store, SystemClock, AllowAll))
    })
    .unwrap();
    (gw, db)
}

fn post(session: &Session<'_, crate::gateway::SharedBackend>, body: &str) {
    let frames = session.call("post", json!({"room": "r", "body": body}));
    assert!(
        frames
            .iter()
            .all(|f| !matches!(f, crate::protocol::ServerFrame::Response { ok: false, .. })),
        "{frames:?}"
    );
}

#[test]
fn the_shared_backend_counts_what_waits_once_for_a_first_post_and_never_again() {
    let (gw, _db) = shared("never-read-shared");
    let backend = gw.session_backend();
    let (alice, bob) = (
        Principal::unattributed("alice"),
        Principal::unattributed("bob"),
    );
    let config = SessionConfig::default();
    let (sa, sb) = (
        Session::over(&backend, &alice, &config),
        Session::over(&backend, &bob, &config),
    );
    post(&sa, "one");
    post(&sa, "two");
    post(&sb, "hello");
    assert_eq!(Backend::first_post_unread(&backend, &bob, "r").unwrap(), 2);
    assert_eq!(sb.first_post_unread("r"), 2);
    // the poster of the first message is not told about itself, and a second post is never a first
    assert_eq!(sa.first_post_unread("r"), 0);
    post(&sb, "again");
    assert_eq!(sb.first_post_unread("r"), 0);
}

#[test]
fn the_shared_backend_refuses_a_caller_the_guard_refuses_and_counts_nothing_for_it() {
    let (gw, _db) = shared("never-read-refused");
    let backend = gw.session_backend();
    let bad = Principal::unattributed("");
    assert!(Backend::first_post_unread(&backend, &bad, "r").is_err());
}

/// A double that overrides no default it need not.
struct Plain(Gateway<SqliteStore>);

impl Backend for Plain {
    fn now(&self) -> i64 {
        self.0.now()
    }
    fn change_token(&self) -> Option<u64> {
        Backend::change_token(&self.0)
    }
    fn head(&self, who: &Principal, room: &str) -> Result<i64> {
        Backend::head(&self.0, who, room)
    }
    fn ack(&self, who: &Principal, room: &str, seq: i64) -> Result<()> {
        Backend::ack(&self.0, who, room, seq)
    }
    fn poll(&self, sub: &mut Subscription, who: &Principal, max: usize) -> Result<Batch> {
        Backend::poll(&self.0, sub, who, max)
    }
    fn check_credential(&self, who: &Principal) -> Result<()> {
        Backend::check_credential(&self.0, who)
    }
    fn handle(&self, who: &Principal, call: Call) -> Vec<ServerFrame> {
        Backend::handle(&self.0, who, call)
    }
    fn verify_credential(&self, member: &str, token: &str) -> Result<Principal> {
        Backend::verify_credential(&self.0, member, token)
    }
    fn note_member_fixed(&self, who: &Principal) {
        Backend::note_member_fixed(&self.0, who);
    }
}

#[test]
fn a_backend_that_does_not_override_the_forwarded_note_refuses_it_rather_than_keeping_it() {
    let g = Gateway::new(
        SqliteStore::open_in_memory().unwrap(),
        SystemClock,
        AllowAll,
    );
    // `Plain` is a double that never overrides `note_forwarded_ignored` (#1649)
    assert!(Plain(g).note_forwarded_ignored("requests=1").is_err());
}

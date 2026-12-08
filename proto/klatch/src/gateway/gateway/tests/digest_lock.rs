//! #2383: a whole digest with nothing to write takes no writer lock, and what a digest reports is unchanged.

use super::*;
use crate::store::test_dir::{TempDb, temp_db};
use crate::store::{SqliteStore, insecure_test_key};
use std::time::Duration;

struct Moving(Rc<std::cell::Cell<i64>>);

impl crate::gateway::Clock for Moving {
    fn now(&self) -> i64 {
        self.0.get()
    }
}

struct World {
    g: Gateway<SqliteStore>,
    at: Rc<std::cell::Cell<i64>>,
    path: TempDb,
}

fn world(name: &str) -> World {
    let path = temp_db(name);
    let store =
        SqliteStore::open_with_timeout(&path, &insecure_test_key(), Duration::from_millis(200))
            .unwrap();
    let at = Rc::new(std::cell::Cell::new(1_000));
    World {
        g: Gateway::new(store, Moving(at.clone()), AllowAll),
        at,
        path,
    }
}

impl World {
    /// The caller's digest while another connection holds the writer lock.
    fn digest_under_lock(&self, who: &Principal) -> crate::domain::Result<Digest> {
        let holder = rusqlite::Connection::open(&*self.path).unwrap();
        holder
            .pragma_update(None, "key", insecure_test_key().sqlcipher_pragma().as_str())
            .unwrap();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();
        let out = self.g.digest(who);
        holder.execute_batch("COMMIT").unwrap();
        out
    }
}

#[test]
fn an_idle_digest_of_a_room_with_open_asks_takes_no_writer_lock() {
    let w = world("idle-digest");
    w.g.join(&alice(), "lobby").unwrap();
    w.g.join(&bob(), "lobby").unwrap();
    w.g.post(&alice(), "lobby", "seeking: a review").unwrap();
    w.g.post(&bob(), "lobby", "seeking: an overlap check")
        .unwrap();
    w.g.digest(&alice()).unwrap();
    w.g.digest(&alice()).unwrap();
    let d = w
        .digest_under_lock(&alice())
        .expect("nothing to write, so no writer lock");
    assert!(d.rooms[0].messages.is_empty() && d.rooms[0].stale.is_empty());
}

#[test]
fn an_idle_digest_after_a_routed_ask_lapsed_takes_no_writer_lock() {
    let w = world("idle-lapsed-route");
    for who in [alice(), bob()] {
        w.g.join(&who, "lobby").unwrap();
    }
    let seq =
        w.g.post(&alice(), "lobby", "seeking: a review")
            .unwrap()
            .seq;
    w.g.claim(
        &bob(),
        "lobby",
        &ClaimSpec::new(&format!("ask:{seq}"), 60, ""),
    )
    .unwrap();
    w.g.digest(&alice()).unwrap();
    w.at.set(2_000);
    for _ in 0..2 {
        w.g.digest(&alice()).unwrap();
    }
    assert!(
        w.g.store
            .route_outcomes("lobby", seq)
            .unwrap()
            .contains(&"lapsed".to_string()),
        "the setup reaches the lapsed route"
    );
    w.digest_under_lock(&alice())
        .expect("a lapse already recorded is not written again");
}

#[test]
fn a_digest_reports_stale_escalated_and_lapsed_asks_and_claim_ages_once() {
    let w = world("digest-content");
    for who in [alice(), bob()] {
        w.g.join(&who, "lobby").unwrap();
    }
    let post = |who: &Principal, body: &str| w.g.post(who, "lobby", body).unwrap().seq;
    let stale = post(&alice(), "seeking: nobody takes this");
    let escalated = post(&alice(), "seeking: nobody can do this");
    for helper in ["h1", "h2"] {
        let h = Principal::unattributed(helper);
        w.g.join(&h, "lobby").unwrap();
        post(&h, &format!("declined #{escalated} cannot: no"));
    }
    let lapsed = post(&alice(), "seeking: bob takes this and vanishes");
    w.g.claim(
        &bob(),
        "lobby",
        &ClaimSpec::new(&format!("ask:{lapsed}"), 60, ""),
    )
    .unwrap();
    w.g.claim(&alice(), "lobby", &ClaimSpec::new("src", 86_400, ""))
        .unwrap();
    w.at.set(1_000 + 7_300);
    let d = w.g.digest(&alice()).unwrap();
    let r = &d.rooms[0];
    let seqs = |asks: &[crate::domain::OpenAsk]| asks.iter().map(|a| a.seq).collect::<Vec<_>>();
    assert_eq!(seqs(&r.stale), [stale, escalated, lapsed]);
    assert_eq!(seqs(&r.escalated), [escalated]);
    assert_eq!(
        r.lapsed
            .iter()
            .map(|(a, by)| (a.seq, by.as_str()))
            .collect::<Vec<_>>(),
        [(lapsed, "bob")]
    );
    assert_eq!(
        r.aged.iter().map(|a| a.path.as_str()).collect::<Vec<_>>(),
        ["src"]
    );
    let again = w.g.digest(&alice()).unwrap();
    let r = &again.rooms[0];
    assert!(
        r.stale.is_empty() && r.escalated.is_empty() && r.lapsed.is_empty() && r.aged.is_empty()
    );
}

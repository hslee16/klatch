//! Test doubles shared by the gateway tests.
use crate::domain::{Claim, Error, MemberInfo, Message, Posted, Principal, Result};
use crate::gateway::{Guard, Operation};
use crate::store::{
    AskStore, ClaimRequest, ClaimStore, CredentialStore, HookEvent, MemberStore, MessageStore,
    NewAudit, NewMessage, PolicyStore, Release, ReviewResolution, ReviewStore, RoomStore, Seat,
    Seq, SqliteStore,
};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

mod admin;
mod claims;
mod messages;

/// A real in-memory store that counts calls and can be told to fail every one.
pub struct SpyStore {
    inner: SqliteStore,
    pub calls: Cell<usize>,
    /// How many times the full unread list was loaded (`read`), so a test can see a path that must not load it (#1415).
    pub reads: Cell<usize>,
    pub fail: Cell<bool>,
    /// How many times a room's open asks were read (`open_asks`), each a test of the body prefix of every message of
    /// the room, so a test can see a digest read them once (#2562).
    pub open_ask_reads: Cell<usize>,
    /// The key of every policy row read (`policy_get`, and `policy_list` by prefix), so a test can bound the reads
    /// of one hook (#2973).
    pub policy_reads: RefCell<Vec<String>>,
    /// Fail only the message id to room lookup (#1328), so a test can see a post fail closed on it alone.
    pub fail_message_room: Cell<bool>,
    /// Called with the key just before a policy write reaches the store: a test uses it to make another connection
    /// act in the window between a check and its write (#897).
    pub before_policy_set: RefCell<Option<PolicyHook>>,
    /// Called in the window a refusal throttle leaves between its look at the record and its write (#1748): after the
    /// store answers a read of the recent refusal rules, and before a throttled write reaches the store. A test uses
    /// it to make another connection write a refusal in that window.
    pub in_refusal_window: RefCell<Option<Box<dyn Fn()>>>,
    /// The labels of each key ring handed to the store, oldest first (#1506): the owner thread of a shared gateway
    /// writes it, so a test on another thread reads what the store held and when.
    pub key_rings: Arc<Mutex<Vec<Vec<String>>>>,
    /// Called once just before the write transaction of a verdict is asked for, with the store behind the spy: a test
    /// uses it to land another verdict between the look at the waiting queue and that write (#2345).
    pub before_verdict_write: RefCell<Option<VerdictHook>>,
    /// Called once just before a post reaches the store: a test uses it to run another releaser between the read of
    /// a due crossing and its post (#2504).
    pub before_post: RefCell<Option<OnceHook>>,
    /// Called once just before a write transaction is asked for, so a test knows another releaser got that far.
    pub before_atomically: RefCell<Option<OnceHook>>,
    /// Fail the write that marks a verdict applied, or the audit row of a crossing: what a store leaves behind when
    /// it stops between the post and the record of it (#2504).
    pub fail_mark_applied: Cell<bool>,
    pub fail_crossing_audit: Cell<bool>,
    /// Fail the audit row of a reviewer or judge verdict (#2513).
    pub fail_verdict_audit: Cell<bool>,
}

type OnceHook = Box<dyn FnOnce()>;

type PolicyHook = Box<dyn Fn(&str)>;
type VerdictHook = Box<dyn FnOnce(&SqliteStore)>;

impl SpyStore {
    pub fn new() -> Self {
        Self::over(SqliteStore::open_in_memory().unwrap())
    }
    /// A spy over a store on disk, so a second connection to the same file can race it.
    fn run_before_verdict_write(&self) {
        if let Some(hook) = self.before_verdict_write.borrow_mut().take() {
            hook(&self.inner);
        }
    }

    pub fn over(inner: SqliteStore) -> Self {
        Self {
            inner,
            calls: Cell::new(0),
            reads: Cell::new(0),
            fail: Cell::new(false),
            open_ask_reads: Cell::new(0),
            policy_reads: RefCell::default(),
            fail_message_room: Cell::new(false),
            before_policy_set: RefCell::new(None),
            in_refusal_window: RefCell::new(None),
            key_rings: Arc::default(),
            before_verdict_write: RefCell::new(None),
            before_post: RefCell::new(None),
            before_atomically: RefCell::new(None),
            fail_mark_applied: Cell::new(false),
            fail_crossing_audit: Cell::new(false),
            fail_verdict_audit: Cell::new(false),
        }
    }
    /// The claim event record as the stats report reads it (#1386).
    pub fn claim_history_for_test(&self) -> crate::domain::ClaimHistory {
        let opts = crate::domain::StatsOptions {
            top: 1,
            ..Default::default()
        };
        self.inner.usage_stats(&opts).unwrap().claims.history
    }

    /// The passive claim counts as the stats report reads them (#1401).
    pub fn passive_counts_for_test(&self) -> crate::domain::PassiveClaimCounts {
        let opts = crate::domain::StatsOptions {
            top: 1,
            ..Default::default()
        };
        self.inner.usage_stats(&opts).unwrap().passive_claims
    }

    /// The whole usage report, for a test of what it prints.
    pub fn stats_for_test(&self, opts: &crate::domain::StatsOptions) -> crate::domain::UsageStats {
        self.inner.usage_stats(opts).unwrap()
    }

    /// Put a member in a room directly, without going through the gateway.
    pub fn inner_join_for_test(&self, room: &str, member: &str) {
        self.inner.join(room, member, 0).unwrap();
    }
    fn gate(&self) -> Result<()> {
        self.calls.set(self.calls.get() + 1);
        if self.fail.get() {
            Err(Error::Backend("store down".into()))
        } else {
            Ok(())
        }
    }
}

/// Records every operation it is asked about; denies rooms listed in `deny_rooms`.
pub struct SpyGuard {
    pub seen: RefCell<Vec<Operation>>,
    pub deny_rooms: Vec<String>,
}

impl SpyGuard {
    pub fn allowing() -> Self {
        Self {
            seen: RefCell::new(Vec::new()),
            deny_rooms: Vec::new(),
        }
    }
    pub fn denying(rooms: &[&str]) -> Self {
        Self {
            seen: RefCell::new(Vec::new()),
            deny_rooms: rooms.iter().map(|r| r.to_string()).collect(),
        }
    }
}

fn room_of(op: &Operation) -> &str {
    op.room().unwrap_or("")
}

impl Guard for std::rc::Rc<SpyGuard> {
    fn check(&self, _who: &Principal, op: &Operation) -> Result<()> {
        self.seen.borrow_mut().push(op.clone());
        if self.deny_rooms.iter().any(|r| r == room_of(op)) {
            Err(Error::Refused {
                rule: "test.deny_room".into(),
                reason: format!("room {} is not allowed", room_of(op)),
            })
        } else {
            Ok(())
        }
    }
}

impl crate::gateway::gateway::AsSpy for SpyStore {
    fn spy_calls(&self) -> usize {
        self.calls.get()
    }
    fn spy_fail(&self, fail: bool) {
        self.fail.set(fail);
    }
}

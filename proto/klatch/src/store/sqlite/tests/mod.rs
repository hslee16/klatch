//! Tests of the SQLite store, by topic.

use super::*;
use crate::store::areas::*;
use crate::store::{ClaimRequest, HookEvent};
use std::time::Duration;

mod anchors;
mod archive;
mod archive_files;
mod archive_gaps;
mod archive_rekey;
mod ask_routing;
mod audit_census;
mod backup_place;
mod bounded_audit;
mod bounded_reads;
mod change_token;
mod claim_age;
mod claim_events;
mod claim_graph;
mod claim_lapse_marks;
mod claim_lapse_prune;
mod claim_lapses;
mod claim_news_writes;
mod claim_retime_news;
mod claims;
mod concurrency;
mod conformance;
mod credentials;
mod cycle_names;
mod cycle_notice;
mod deferred_checkpoint;
mod delivery;
mod digest_lock;
mod empty_store_with_log;
mod encryption;
mod false_deadlock;
mod generation;
mod immediate_txn;
mod import;
mod import_cursor;
mod key_variants;
mod label_keys;
mod long_tasks;
mod machine_checkpoint;
mod machine_status;
mod members;
mod messages;
mod migration_property;
mod migrations;
mod open_retry;
mod path_echo;
mod plaintext;
mod pr_claims;
mod read_only_probes;
mod refusal_bound;
mod review;
mod review_model;
mod runs;
mod schema_equality;
mod seats;
mod seats_dynamic;
mod settled_asks;
mod shown;
mod stats;
mod stats_ask_close;
mod stats_events;
mod stats_fixture;
mod stats_golden;
mod stats_handoff;
mod throttle_summary;
mod txn_guards;
mod wait_cycles;
mod words_index;

pub(super) fn store() -> SqliteStore {
    SqliteStore::open_in_memory().unwrap()
}

pub(super) type Pairs = Vec<(String, String)>;

pub(super) fn changes(s: &SqliteStore, room: &str, member: &str, now: i64) -> (Pairs, Pairs) {
    let c = s.claim_changes(room, member, now).unwrap();
    (
        c.added.into_iter().map(|c| (c.owner, c.path)).collect(),
        c.released.into_iter().map(|c| (c.owner, c.path)).collect(),
    )
}

pub(super) fn pair(o: &str, p: &str) -> (String, String) {
    (o.to_string(), p.to_string())
}

pub(super) use crate::store::test_dir::{TempDb, temp_db};

/// A plain connection to a file, unlocked with the test key: for building an old-schema database or holding a lock.
pub(super) fn keyed(path: &std::path::Path) -> Connection {
    let c = Connection::open(path).unwrap();
    c.pragma_update(
        None,
        "key",
        crate::store::insecure_test_key()
            .sqlcipher_pragma()
            .as_str(),
    )
    .unwrap();
    c
}

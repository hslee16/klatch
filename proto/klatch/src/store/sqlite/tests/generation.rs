//! The store generation (#2868): a counter inside the store that rises when an audited act is recorded, so a copy of
//! the file from before the act reads lower than a counter kept outside the store.
use super::*;
use crate::store::NewAudit;
use crate::store::PolicyStore;
use crate::store::test_dir::temp_db;

fn open(path: &std::path::Path) -> SqliteStore {
    SqliteStore::open(path, &crate::store::insecure_test_key()).unwrap()
}

fn act(s: &SqliteStore) {
    let entry = NewAudit {
        action: "revoke",
        target: "bob",
        detail: "",
    };
    s.record_audit(&entry, 10).unwrap();
}

#[test]
fn a_new_store_reads_generation_zero() {
    assert_eq!(store().generation().unwrap(), 0);
}

#[test]
fn bumping_raises_the_generation_by_one_each_time() {
    let s = store();
    assert_eq!(s.bump_generation().unwrap(), 1);
    assert_eq!(s.bump_generation().unwrap(), 2);
    assert_eq!(s.generation().unwrap(), 2);
}

#[test]
fn an_audited_act_raises_the_generation() {
    let s = store();
    act(&s);
    act(&s);
    assert_eq!(s.generation().unwrap(), 2);
}

#[test]
fn the_generation_is_kept_when_the_store_is_reopened() {
    let path = temp_db("generation-reopen");
    {
        let s = open(&path);
        act(&s);
    }
    assert_eq!(open(&path).generation().unwrap(), 1);
}

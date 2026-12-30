//! Archive behaviour the first Linux mutation run of the archive module found no library test for (#2293).

use super::*;
use crate::domain::Attribution;
use crate::keys::{Key, LabelKeys};
use crate::store::{check_store, insecure_test_key};

#[test]
fn every_room_with_a_message_is_listed_once_and_no_other() {
    let s = store();
    assert!(s.message_rooms().unwrap().is_empty());
    for room in ["b", "a", "quiet"] {
        s.join(room, "alice", 1).unwrap();
    }
    for room in ["b", "a", "b"] {
        s.post(Seat::new(room, "alice"), "hello", 2).unwrap();
    }
    assert_eq!(s.message_rooms().unwrap(), ["a", "b"]);
}

#[test]
fn the_integrity_check_reads_the_archive_databases_and_nothing_else_in_their_directory() {
    let dir = crate::store::test_dir::TestDir::new("check-archives");
    let db = dir.join("rooms.db");
    let key = insecure_test_key();
    let archives = dir.join("archive");
    std::fs::create_dir(&archives).unwrap();
    let s = SqliteStore::open(&db, &key).unwrap();
    s.join("r", "alice", 1).unwrap();
    s.post(Seat::new("r", "alice"), "old", 10).unwrap();
    s.archive_before("r", 500, &archives.join("r-1.db"), &key)
        .unwrap();
    drop(s);
    std::fs::write(archives.join("notes.txt"), "mine").unwrap();
    // the tombstone is accounted for only when the archive file is opened; the note is not opened at all
    assert_eq!(check_store(&db, &key).unwrap(), Vec::<String>::new());
}

#[test]
fn the_hook_of_a_reseal_is_told_how_many_files_are_done() {
    let dir = crate::store::test_dir::TestDir::new("reseal-count");
    let store_key = insecure_test_key();
    let old = Key::from_bytes([0x33; 32]);
    let new = Key::from_bytes([0x44; 32]);
    for name in ["r-1.db", "r-2.db"] {
        let s = store();
        s.policy_set("sealed:secret", Some("1"), 1).unwrap();
        s.set_label_keys(LabelKeys::new().with("secret", Key::from_bytes([0x33; 32])));
        s.join("r", "alice", 1).unwrap();
        s.post_as(
            &NewMessage::new(("r", "alice"), Attribution::Unattributed, "secret", "text"),
            10,
        )
        .unwrap();
        s.archive_before("r", 500, &dir.join(name), &store_key)
            .unwrap();
    }
    let told = std::cell::RefCell::new(Vec::new());
    let moved = crate::store::sqlite::archive_keys::reseal_archives_hooked(
        &dir,
        &store_key,
        "secret",
        (&old, &new),
        &|done| {
            told.borrow_mut().push(done);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(moved, 2);
    assert_eq!(told.into_inner(), [1, 2]);
}

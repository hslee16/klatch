//! The store and its key are both gone and the count of administrative acts kept beside the key remains (#3000). The
//! store made next starts from that number: it is not refused, and the number is never lowered. Temporary homes only.
mod common;

use common::*;
use std::path::{Path, PathBuf};

fn key_file(h: &Home) -> PathBuf {
    std::fs::read_dir(h.0.join("keys"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "key"))
        .unwrap()
}

/// A home whose store and key are both removed, with `3` kept beside where the key was. Also returns the removed
/// store and key, as someone who saved them beforehand would hold them.
fn home_with_only_the_number() -> (Home, PathBuf, Vec<(PathBuf, Vec<u8>)>) {
    let h = Home::new().with_store();
    let key = key_file(&h);
    let kept = key.with_extension("gen");
    std::fs::write(&kept, "3").unwrap();
    let saved = [h.0.join("rooms.db"), key]
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .to_vec();
    for (path, _) in &saved {
        std::fs::remove_file(path).unwrap();
    }
    remove_logs(&h.0);
    (h, kept, saved)
}

fn remove_logs(home: &Path) {
    for name in ["rooms.db-wal", "rooms.db-shm"] {
        let _ = std::fs::remove_file(home.join(name));
    }
}

fn number(kept: &Path) -> String {
    std::fs::read_to_string(kept).unwrap()
}

#[test]
fn a_store_made_where_only_the_number_is_left_is_not_refused() {
    let (h, kept, _) = home_with_only_the_number();
    h.ok("alice", &["join", "r"]);
    h.ok("alice", &["who", "r"]);
    // joining is itself an act: the number goes on up from where it was
    assert!(number(&kept).parse::<u64>().unwrap() >= 3);
}

#[test]
fn the_removed_store_and_key_put_back_are_still_refused_as_older() {
    let (h, kept, saved) = home_with_only_the_number();
    h.ok("alice", &["who", "lobby"]);
    remove_logs(&h.0);
    for (path, bytes) in &saved {
        std::fs::write(path, bytes).unwrap();
    }
    let o = h.run("alice", &["who", "lobby"]);
    assert!(!o.status.success());
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(said.contains("older copy"), "{said}");
    assert_eq!(number(&kept), "3");
}

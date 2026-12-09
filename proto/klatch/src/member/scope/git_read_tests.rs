//! The `.git` pointer and `commondir` are read bounded and never block on a FIFO (#2393).

use super::*;
use crate::store::test_dir::TestDir;
use std::path::Path;

/// Run `f` on a thread; a regression that blocks fails here instead of hanging the suite.
fn within_five_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("the read blocked (a FIFO was opened for reading)")
}

#[cfg(unix)]
fn mkfifo(path: &Path) {
    // `sh` is on the no-telemetry program list; a unit test may use it, and no unsafe site is added (#1636)
    let ok = std::process::Command::new("sh")
        .args(["-c", "mkfifo \"$0\""])
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok, "mkfifo");
}

fn worktree(tag: &str) -> (TestDir, std::path::PathBuf) {
    let d = TestDir::new(tag);
    let work = d.join("work");
    std::fs::create_dir_all(d.join("x")).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join(".git"), "gitdir: ../x\n").unwrap();
    let work = std::fs::canonicalize(work).unwrap();
    (d, work)
}

#[cfg(unix)]
#[test]
fn a_fifo_named_commondir_does_not_block_and_the_gitdir_is_used() {
    let (d, work) = worktree("gr-commondir-fifo");
    mkfifo(&d.join("x").join("commondir"));
    let found = within_five_seconds(move || git_common_dir(&work));
    assert_eq!(found, Some(std::fs::canonicalize(d.join("x")).unwrap()));
}

#[cfg(unix)]
#[test]
fn a_fifo_named_dot_git_does_not_block() {
    let d = TestDir::new("gr-dotgit-fifo");
    let work = d.join("work");
    std::fs::create_dir_all(&work).unwrap();
    mkfifo(&work.join(".git"));
    let work = std::fs::canonicalize(work).unwrap();
    let found = within_five_seconds(move || git_common_dir(&work));
    assert_eq!(found, None);
}

#[cfg(unix)]
#[test]
fn read_small_refuses_a_fifo_without_blocking() {
    let d = TestDir::new("gr-small-fifo");
    let f = d.join("pointer");
    mkfifo(&f);
    assert_eq!(within_five_seconds(move || read_small(&f)), None);
}

#[test]
fn an_oversized_dot_git_is_refused_not_truncated() {
    let (d, work) = worktree("gr-big-dotgit");
    let mut text = String::from("gitdir: ../x");
    text.push_str(&" ".repeat(10_000));
    std::fs::write(work.join(".git"), text).unwrap();
    assert_eq!(git_common_dir(&work), None);
    drop(d);
}

#[test]
fn an_oversized_commondir_is_refused_and_the_gitdir_is_used() {
    let (d, work) = worktree("gr-big-commondir");
    std::fs::write(d.join("x").join("commondir"), "a".repeat(10_000)).unwrap();
    assert_eq!(
        git_common_dir(&work),
        Some(std::fs::canonicalize(d.join("x")).unwrap())
    );
}

#[test]
fn regular_pointer_files_still_work() {
    let (d, work) = worktree("gr-regular");
    std::fs::create_dir_all(d.join("common")).unwrap();
    std::fs::write(d.join("x").join("commondir"), "../common\n").unwrap();
    assert_eq!(
        git_common_dir(&work),
        Some(std::fs::canonicalize(d.join("common")).unwrap())
    );
}

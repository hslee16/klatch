//! No test leaves a process behind, even when the test process is killed (#2939). One helper for every crate: it is
//! included with `#[path]` where it is needed.

#![allow(dead_code)] // each including test uses its own part

use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// The shell guard, also run by the shell, Python and TypeScript tests from its file.
pub const SCRIPT: &str = include_str!("orphan-guard.sh");

/// Longer than any test keeps a server up.
pub const MAX_SECS: u64 = 600;

/// A guard on a freshly spawned child (`command.spawn().guarded()`): for a server or a stand-in that would run on for ever.
pub trait Guarded {
    fn guarded(self) -> std::io::Result<Child>;
}

impl Guarded for std::io::Result<Child> {
    fn guarded(self) -> std::io::Result<Child> {
        self.inspect(|child| guard(child.id()))
    }
}

/// Guard the child `pid`: it is killed (kill -9) if this test process goes away, or after [`MAX_SECS`].
pub fn guard(pid: u32) {
    guard_for(std::process::id(), pid, MAX_SECS);
}

/// Kill `target` when `watch` is gone or after `secs`. The guard has its own process group, so a kill of the test's
/// group does not take it too.
pub fn guard_for(watch: u32, target: u32, secs: u64) {
    let mut guard = Command::new("sh")
        .args(["-c", SCRIPT, "orphan-guard"])
        .args([watch.to_string(), target.to_string(), secs.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .expect("start the orphan guard");
    std::thread::spawn(move || guard.wait());
}

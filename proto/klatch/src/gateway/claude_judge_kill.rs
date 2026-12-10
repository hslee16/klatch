//! The one reviewed `unsafe` site of the judge child supervision (#2698): killing the child's whole process group.

/// Sends SIGKILL to every process in the process group `pgid`. The child was started with `process_group(0)`, so its
/// group id is its own pid and no process of this program is in it.
#[cfg(unix)]
pub(super) fn kill_group(pgid: u32) {
    let Ok(pgid) = i32::try_from(pgid) else {
        return;
    };
    if pgid <= 1 {
        return;
    }
    // SAFETY: `kill` takes two integers and touches no memory. A negative first argument names the process group
    // `pgid`, which is greater than 1 here, so it never names this program's own group, every process, or a single one.
    // A failure (the group is already gone) is ignored.
    unsafe {
        libc::kill(-pgid, libc::SIGKILL);
    }
}

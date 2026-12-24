//! The Pi and omp session record (#3185): what lets the lease rules see that a Pi or omp session has ended, found the way
//! the Claude Code registry finds a Claude one, with a record klatch itself writes in its own directory.
//!
//! Neither harness exposes its process id or a liveness handle to an extension, so the extension hands klatch its own pid
//! (`process.pid`) and its native session id, and klatch does not trust the pid: it is recorded only when it is a process
//! above the caller (the extension runs klatch as a child, so the harness is an ancestor), which a member can only use to
//! name its own harness, never another member's process (the forgery class of #1706 and #1718). The record carries the
//! program the process was running (`ps -o comm=`, read here, not typed by anyone), because the program of Pi (node) and
//! omp (bun) is not known in advance: a pid reused by another program reads as gone. A record is believed only while its
//! process is alive and started when it says; it grants no capability and changes no name.

use crate::harness::ancestry::worth_visiting;
use crate::harness::liveness::{Liveness, check_with};
pub use crate::harness::own_records::OwnRegistry;
use crate::harness::own_records::remove_stale_temps;
use crate::harness::process::{Lookup, ProcessTable};
use crate::harness::record::{Record, Registry};
use std::path::{Path, PathBuf};

/// How old a leftover temporary file must be before a write removes it.
const STALE_TEMP: std::time::Duration = std::time::Duration::from_secs(60);

/// Where the records live under klatch's home directory.
pub fn piomp_registry_dir(home: &Path) -> PathBuf {
    home.join("harness").join("piomp")
}

/// Why no record was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRecorded {
    /// The declared pid is not a process above the caller (or is the caller itself).
    NotAncestor,
    /// The process table could not be read.
    TableUnreadable,
    /// The directory or file could not be made safely.
    Unwritable,
}

/// What the extension knows of the session: its native id, directory and member name.
pub struct SessionFacts<'a> {
    pub session_id: &'a str,
    pub cwd: &'a str,
    pub name: Option<&'a str>,
}

/// Whether `command` (as `ps -o comm=` prints it) is the program `recorded`: the same last path component, never empty.
fn same_program(command: &str, recorded: &str) -> bool {
    let last = |s: &str| s.rsplit('/').next().map(str::to_string).unwrap_or_default();
    let (a, b) = (last(command), last(recorded));
    !a.is_empty() && a == b
}

/// The identity check of a record klatch wrote: the process runs, started when the record says, and is the program the
/// record names. A record with no program is never live.
pub fn check_recorded(rec: &Record, procs: &dyn ProcessTable, domain: &str) -> Liveness {
    let program = rec.program.clone();
    check_with(rec, procs, domain, |command| {
        program.as_deref().is_some_and(|p| same_program(command, p))
    })
}

/// `declared` (a process above `from`): its start time and program, or why it is not one. Bounded, never revisits a pid,
/// and any unreadable answer ends the walk.
fn ancestor_facts(
    from: u32,
    declared: u32,
    procs: &dyn ProcessTable,
) -> Result<(String, String), NotRecorded> {
    let mut seen = Vec::new();
    let mut pid = from;
    while worth_visiting(pid, &seen) {
        seen.push(pid);
        match procs.lookup(pid) {
            // the caller itself is not its own harness
            Lookup::Found(info) if pid == declared && pid != from => {
                return Ok((info.start_utc, info.command));
            }
            Lookup::Found(info) => pid = info.ppid,
            Lookup::Missing => break,
            Lookup::Unreadable => return Err(NotRecorded::TableUnreadable),
        }
    }
    Err(NotRecorded::NotAncestor)
}

/// Whether `declared` is a process above `from` (and not `from` itself), by a read of the process table.
pub fn is_above(from: u32, declared: u32, procs: &dyn ProcessTable) -> Result<(), NotRecorded> {
    crate::harness::process::pinned(procs, |procs| {
        ancestor_facts(from, declared, procs).map(|_| ())
    })
}

/// The record's text, in the shape of a Claude Code registry record plus the program.
fn record_text(
    pid: u32,
    (start, program): (&str, &str),
    domain: &str,
    facts: &SessionFacts,
) -> String {
    let mut v = serde_json::json!({
        "pid": pid,
        "sessionId": facts.session_id,
        "cwd": facts.cwd,
        "procStart": start,
        "pidDomain": domain,
        "program": program,
    });
    if let Some(name) = facts.name {
        v["name"] = name.into();
    }
    v.to_string()
}

/// The registry directory, made if it is missing: never a symlink, always ours and mode 0700.
fn safe_dir(dir: &Path, uid: u32) -> Result<(), NotRecorded> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let bad = |_| NotRecorded::Unwritable;
    match std::fs::symlink_metadata(dir) {
        Ok(m) if !m.is_dir() => return Err(NotRecorded::Unwritable),
        Ok(m) if m.uid() != uid => return Err(NotRecorded::Unwritable),
        Ok(_) => {}
        Err(_) => std::fs::create_dir_all(dir).map_err(bad)?,
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(bad)
}

/// Remove the records of processes that are gone (dead, the pid reused, or no longer the recorded program). A record that
/// cannot be judged (another pid domain, an unreadable table) is kept.
fn prune(dir: &Path, procs: &dyn ProcessTable, domain: &str) {
    let registry = OwnRegistry {
        dir: dir.to_path_buf(),
        uid: crate::harness::this_uid(),
    };
    remove_stale_temps(dir, STALE_TEMP);
    for rec in registry.records().0 {
        if matches!(
            check_recorded(&rec, procs, domain),
            Liveness::Dead | Liveness::Reused | Liveness::NotHarness
        ) {
            let _ = std::fs::remove_file(dir.join(format!("{}.json", rec.pid)));
        }
    }
}

/// Write the record of the process `declared` into `dir`, when it is a process above `from` (the caller's own pid).
/// Nothing is written, not even the directory, otherwise.
pub fn write_session_record(
    dir: &Path,
    (from, declared): (u32, u32),
    facts: &SessionFacts,
    (procs, domain): (&dyn ProcessTable, &str),
) -> Result<u32, NotRecorded> {
    // one read of the process table serves the walk and the prune
    crate::harness::process::pinned(procs, |procs| {
        write_pinned(dir, (from, declared), facts, (procs, domain))
    })
}

fn write_pinned(
    dir: &Path,
    (from, declared): (u32, u32),
    facts: &SessionFacts,
    (procs, domain): (&dyn ProcessTable, &str),
) -> Result<u32, NotRecorded> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let (start, program) = ancestor_facts(from, declared, procs)?;
    safe_dir(dir, crate::harness::this_uid())?;
    prune(dir, procs, domain);
    let text = record_text(declared, (&start, &program), domain, facts);
    let temp = dir.join(format!(".{declared}.tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&temp);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&temp, dir.join(format!("{declared}.json"))));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(NotRecorded::Unwritable);
    }
    Ok(declared)
}

#[cfg(test)]
mod tests;

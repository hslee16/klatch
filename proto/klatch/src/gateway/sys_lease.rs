//! The real lease source: finds a member's session in the harness registry (and in klatch's own Pi, omp and Codex records) and probes it (#304). Same machine and
//! same user only; a session that is not in the registry (another machine, a bot, a registry that moved) is not
//! probed at all, so its claims keep their TTL.

use crate::gateway::{LeaseSource, Observed};
use crate::harness::Record;
use crate::harness::{
    FileMeta, FsRegistry, Host, OwnRegistry, ProcRow, ProcessTable, PsTable, SysHost, Thresholds,
    Turn, Verdict, probe, probe_recorded,
};
use std::path::{Path, PathBuf};

/// What a lookup reads: the Claude Code registry, klatch's own Pi and omp records, and its Codex records.
type Registries<'a> = (
    &'a FsRegistry,
    Option<&'a OwnRegistry>,
    Option<&'a OwnRegistry>,
);

pub struct SysLeaseSource {
    registry: FsRegistry,
    /// klatch's own records of Pi and omp sessions (#3185); none when klatch's home is not known.
    own: Option<OwnRegistry>,
    /// The Codex records (#884, #3198) under klatch's home; none when it is not known.
    codex: Option<OwnRegistry>,
    host: SysHost,
    domain: &'static str,
}

impl SysLeaseSource {
    /// The registry and files under a home directory.
    pub fn under_home(home: &Path) -> SysLeaseSource {
        let host = SysHost::standard(home);
        SysLeaseSource {
            registry: FsRegistry {
                dir: host.registry_dir.clone(),
            },
            own: None,
            codex: None,
            host,
            domain: crate::harness::this_pid_domain(),
        }
    }

    /// Also read the Pi and omp records in `dir` (`harness/piomp` under klatch's home, #3185).
    pub fn with_piomp_dir(mut self, dir: PathBuf) -> SysLeaseSource {
        self.own = Some(OwnRegistry {
            dir,
            uid: crate::harness::this_uid(),
        });
        self
    }

    /// Also read the Codex records in `dir` (`harness/codex` under klatch's home, #3198).
    pub fn with_codex_dir(mut self, dir: PathBuf) -> SysLeaseSource {
        self.codex = Some(OwnRegistry {
            dir,
            uid: crate::harness::this_uid(),
        });
        self
    }
}

/// The real host with the clock the gateway runs on, so a controlled clock moves file ages too.
struct AtTime<'a> {
    inner: &'a SysHost,
    now_ms: u64,
}

impl Host for AtTime<'_> {
    fn now_ms(&self) -> u64 {
        self.now_ms
    }
    fn procs(&self) -> Option<Vec<ProcRow>> {
        self.inner.procs()
    }
    fn turn(&self, pid: u32) -> Turn {
        self.inner.turn(pid)
    }
    fn transcript(&self, rec: &Record) -> Option<FileMeta> {
        self.inner.transcript(rec)
    }
    fn task_output(&self, rec: &Record) -> Option<FileMeta> {
        self.inner.task_output(rec)
    }
}

impl LeaseSource for SysLeaseSource {
    fn observe(&self, member: &str, session_id: &str, now_ms: u64) -> Option<Observed> {
        self.observe_all(&[(member.to_string(), session_id.to_string())], now_ms)
            .pop()
            .flatten()
    }

    /// One read of the process table for the whole pass, shared by every holder (#2499).
    fn observe_all(&self, holders: &[(String, String)], now_ms: u64) -> Vec<Option<Observed>> {
        let host = AtTime {
            inner: &self.host,
            now_ms,
        };
        let sessions: Vec<&str> = holders.iter().map(|(_, s)| s.as_str()).collect();
        observe_many_in(
            (&self.registry, self.own.as_ref(), self.codex.as_ref()),
            &PsTable,
            &host,
            self.domain,
            &sessions,
        )
    }
}

/// A host whose process listing was read once and is handed out again.
struct Listed<'a> {
    inner: &'a dyn Host,
    rows: Option<Vec<ProcRow>>,
}

impl Host for Listed<'_> {
    fn now_ms(&self) -> u64 {
        self.inner.now_ms()
    }
    fn procs(&self) -> Option<Vec<ProcRow>> {
        self.rows.clone()
    }
    fn turn(&self, pid: u32) -> Turn {
        self.inner.turn(pid)
    }
    fn transcript(&self, rec: &Record) -> Option<FileMeta> {
        self.inner.transcript(rec)
    }
    fn task_output(&self, rec: &Record) -> Option<FileMeta> {
        self.inner.task_output(rec)
    }
}

/// `observe_in` for several sessions with one pin of the process table and one listing of it (#2499). Each answer is
/// the one `observe_in` gives for that session alone.
fn observe_many_in(
    registry: Registries,
    procs: &dyn ProcessTable,
    host: &dyn Host,
    domain: &str,
    sessions: &[&str],
) -> Vec<Option<Observed>> {
    if sessions.is_empty() {
        return Vec::new();
    }
    let pinned = procs.pin();
    let procs: &dyn ProcessTable = pinned.as_deref().unwrap_or(procs);
    let listed = Listed {
        inner: host,
        rows: host.procs(),
    };
    let alive = listed
        .rows
        .as_ref()
        .map(|rows| rows.iter().map(|p| p.pid).collect());
    sessions
        .iter()
        .map(|s| observe_in_with(registry, procs, &listed, domain, s, &alive))
        .collect()
}

/// What the registry, the process table and the host say about `session_id`, as the lease rules need it (#1706).
///
/// Every record that claims the session id is probed, because a same-user process can write a record carrying any
/// session id under any pid (a low live pid to read as gone and shorten the victim's claims, or a live process named
/// like the harness to read as alive and keep a dead member's claims from ever lapsing). One record: it is the
/// session's. More than one: if none of them is the live harness the answer is `Gone`, which is true whichever of them
/// is the real one; otherwise the records disagree about who the session is and nothing here can tell the real one from
/// the forged, so the answer is `None` and the lease is left alone (neither extended nor shortened; its TTL decides).
/// A harness restarted under a new pid with the stale file of the old one left behind lands here too, and lapses by TTL.
///
/// A listing a bound cut (more records than the scan reads, a flood of fresher ones) is an incomplete view: the record
/// found may be a forged one with the real one cut out, and what is absent may be only unread. The answer is then `None`
/// whatever was found (a planted `Gone`, which shortens claims, and a single forged alive record are no longer acted on).
/// A cut is reported only when a running pid's record was left unread. The records of pids that do not run past the
/// record bound are still opened for their session ids (#1712), so a dead member's real record behind a flood of
/// running-pid records is a second (Gone) claim and a forged alive record of the same session id reads as `None`; if
/// dead-pid names are left even past the open bound, an alive answer is `None` too and `Gone` stands. With no process
/// table (it fails closed) any cut is reported, so more than `MAX_ENTRIES` record files give `None`.
#[cfg(test)]
fn observe_in(
    registry: &FsRegistry,
    procs: &dyn ProcessTable,
    host: &dyn Host,
    domain: &str,
    session_id: &str,
    alive: &Option<std::collections::HashSet<u32>>,
) -> Option<Observed> {
    observe_in_with(
        (registry, None, None),
        procs,
        host,
        domain,
        session_id,
        alive,
    )
}

/// `observe_in` that also counts klatch's own records of Pi and omp sessions (#3185): a record of the session found there
/// is probed against the program it names and weighed with the Claude Code ones by the same rules (more than one record
/// of a session that do not all read as gone leaves the lease alone).
fn observe_in_with(
    (registry, own, codex): Registries,
    procs: &dyn ProcessTable,
    host: &dyn Host,
    domain: &str,
    session_id: &str,
    alive: &Option<std::collections::HashSet<u32>>,
) -> Option<Observed> {
    // one read of the process table for every record (a lookup on the real one runs `ps -A`, #1569)
    let pinned = procs.pin();
    let procs: &dyn ProcessTable = pinned.as_deref().unwrap_or(procs);
    let scan = registry.scan_alive(alive.as_ref());
    if scan.as_ref().is_some_and(|s| s.truncated) {
        return None;
    }
    let (records, dead_sessions, dead_unread) = scan.map_or((Vec::new(), Vec::new(), false), |s| {
        (s.records, s.dead_sessions, s.dead_unread)
    });
    let claims: Vec<Record> = records
        .into_iter()
        .filter(|r| r.session_id == session_id)
        .collect();
    let mut seen: Vec<Observed> = claims
        .iter()
        .map(|rec| {
            let p = probe(rec, procs, domain, host, None, &Thresholds::default());
            Observed {
                verdict: p.verdict,
                quiet_for_ms: p.evidence.quiet_for_ms,
            }
        })
        .collect();
    // klatch's own records of Pi and omp sessions: the same weighing, probed against the program each names
    if let Some(own) = own {
        use crate::harness::Registry;
        let (records, _) = own.records_ranked(alive.as_ref());
        seen.extend(
            records
                .iter()
                .filter(|r| r.session_id == session_id)
                .map(|rec| {
                    let p =
                        probe_recorded(rec, procs, domain, (host, None, &Thresholds::default()));
                    Observed {
                        verdict: p.verdict,
                        quiet_for_ms: p.evidence.quiet_for_ms,
                    }
                }),
        );
    }
    // klatch's Codex records (#3198): a Codex record carries no program, and the program is `codex`, the one its writer looked
    // for; so one that has none is read as that, and a record that already names one keeps it
    if let Some(codex) = codex {
        use crate::harness::Registry;
        let (records, _) = codex.records_ranked(alive.as_ref());
        seen.extend(
            records
                .into_iter()
                .filter(|r| r.session_id == session_id)
                .map(|mut rec| {
                    rec.program
                        .get_or_insert_with(|| crate::harness::CODEX_PROGRAM.to_string());
                    let p =
                        probe_recorded(&rec, procs, domain, (host, None, &Thresholds::default()));
                    Observed {
                        verdict: p.verdict,
                        quiet_for_ms: p.evidence.quiet_for_ms,
                    }
                }),
        );
    }
    // claims read past the record bound, of pids that do not run (#1712): each is a Gone claim
    let gone = Observed {
        verdict: Verdict::Gone,
        quiet_for_ms: None,
    };
    seen.extend(
        dead_sessions
            .iter()
            .filter(|s| *s == session_id)
            .map(|_| gone),
    );
    match seen.as_slice() {
        [] => None,
        // a dead-pid name left unread may be a second claim: only Gone, true whichever claim is real, stands
        [one] if dead_unread && one.verdict != Verdict::Gone => None,
        [one] => Some(*one),
        many if many.iter().all(|o| o.verdict == Verdict::Gone) => Some(many[0]),
        _ => None,
    }
}

#[cfg(test)]
mod at_time_tests;

#[cfg(test)]
mod observe_tests;

#[cfg(test)]
mod piomp_tests;

#[cfg(test)]
mod codex_tests;

#[cfg(test)]
mod batch_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{ProcessTable, Verdict};

    fn home(tag: &str) -> crate::store::test_dir::TestDir {
        let d = crate::store::test_dir::TestDir::new(&format!("syslease-{tag}"));
        std::fs::create_dir_all(d.join(".claude/sessions")).unwrap();
        d
    }

    fn record_for_this_process(home: &Path, session: &str) {
        let pid = std::process::id();
        let start = PsTable.info(pid).expect("ps sees this process").start_utc;
        let domain = crate::harness::this_pid_domain();
        let json = format!(
            r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w","procStart":"{start}","pidDomain":"{domain}","status":"busy","statusUpdatedAt":1}}"#
        );
        std::fs::write(home.join(format!(".claude/sessions/{pid}.json")), json).unwrap();
    }

    #[test]
    fn a_session_not_in_the_registry_is_not_probed() {
        let h = home("absent");
        assert!(
            SysLeaseSource::under_home(&h)
                .observe("m", "nope", 5_000)
                .is_none()
        );
    }

    #[test]
    fn a_record_the_harness_removed_at_exit_is_not_a_verdict() {
        // #1314: Claude Code removes `<pid>.json` when a session exits (seen on a live registry: only running pids
        // keep a record). So a session that ended without running SessionEnd (a background session the daemon
        // stopped) reads as "not in the registry", the same answer as another machine, a bot or a harness with no
        // such registry. That is `None`, never `Gone`, so its claims keep their TTL: nothing here can tell an ended
        // Claude Code session from one that was never probeable. Before that changes, a member bound to a Claude
        // Code session must be told apart first.
        let h = home("removed");
        record_for_this_process(&h, "sess-2");
        let src = SysLeaseSource::under_home(&h);
        assert_eq!(
            src.observe("m", "sess-2", 5_000).unwrap().verdict,
            Verdict::Gone
        );
        std::fs::remove_file(h.join(format!(".claude/sessions/{}.json", std::process::id())))
            .unwrap();
        assert!(src.observe("m", "sess-2", 5_000).is_none());
    }

    #[test]
    fn a_registered_process_that_is_not_the_harness_reads_as_gone() {
        // the real path end to end: registry file, ps identity (this test binary is not named claude), verdict
        let h = home("gone");
        record_for_this_process(&h, "sess-1");
        let seen = SysLeaseSource::under_home(&h)
            .observe("m", "sess-1", 5_000)
            .unwrap();
        assert_eq!(seen.verdict, Verdict::Gone);
    }
}

#[cfg(test)]
mod forged_tests {
    use super::*;
    use crate::harness::ProcessTable;

    #[test]
    fn forged_records_for_pids_that_do_not_run_do_not_hide_a_running_session() {
        let h = crate::store::test_dir::TestDir::new("syslease-forged");
        let dir = h.join(".claude/sessions");
        std::fs::create_dir_all(&dir).unwrap();
        let pid = std::process::id();
        let start = crate::harness::PsTable.info(pid).unwrap().start_utc;
        let rec = |pid: u32, session: &str, start: &str| {
            format!(
                r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w","procStart":"{start}","pidDomain":"x"}}"#
            )
        };
        let real = dir.join(format!("{pid}.json"));
        std::fs::write(&real, rec(pid, "real", &start)).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&real)
            .unwrap()
            .set_modified(
                std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400),
            )
            .unwrap();
        for forged in 4_000_000..4_000_000 + 300u32 {
            std::fs::write(dir.join(format!("{forged}.json")), rec(forged, "fake", "t")).unwrap();
        }
        let seen = SysLeaseSource::under_home(&h).observe("m", "real", 5_000);
        assert!(seen.is_some(), "the running session was hidden");
    }
}

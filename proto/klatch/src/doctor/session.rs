//! The checks about the machine around klatch: Codex, the coding-agent session this runs in, and the harness registry
//! with its liveness probe.

use super::{Report, Status};
use klatch::domain::shown_path;
use klatch::harness::PsTable;
use std::path::Path;

/// Codex: whether klatch's hooks in its config are trusted (an untrusted hook is skipped silently, #544) and whether
/// `codex queue` exists (#545). Reads the Codex files and runs `codex --version` and `codex queue --help`, which need
/// no login; writes nothing.
pub(super) fn check_codex(r: &mut Report, home: Option<&Path>, project_dir: &Path) {
    let hooks = crate::codex::codex_home(std::env::var_os("CODEX_HOME"), home)
        .map(|dir| crate::codex::hook_findings(&dir, Some(project_dir)))
        .unwrap_or_default();
    // klatch hooks are there: say what the harness table says about waking an idle Codex session (#2324)
    let wake = (!hooks.is_empty())
        .then(|| format!("codex wake: {}", klatch::harness::wake_row("codex").note));
    let found = hooks
        .into_iter()
        .chain(std::iter::once(crate::codex::queue_finding()));
    for f in found {
        let status = if f.ok { Status::Ok } else { Status::Warn };
        r.add(status, f.line, f.fix.as_deref());
    }
    if let Some(line) = wake {
        r.add(Status::Ok, line, None);
    }
}

/// The harness probe (#482): what `claude --version` says about the features that depend on the harness version.
/// A version below the floor is a warning (the wake watcher is off, the rest works); no `claude` on the path is a plain
/// ok line; an answer that is no version is a warning that turns nothing off.
pub(super) fn check_harness(r: &mut Report) -> bool {
    use klatch::harness::{ClaudeProbe, Support, probe_claude, wake_support_of};
    let probe = probe_claude();
    let support = wake_support_of(&probe);
    let answered = matches!(probe, ClaudeProbe::Answered(_));
    match (&support, &probe) {
        (Support::Supported(_), _) => {
            r.add(Status::Ok, format!("harness: {}", support.say()), None)
        }
        (Support::Unsupported(_), _) => r.add(
            Status::Warn,
            format!("harness: {}", support.say()),
            Some(
                "upgrade Claude Code (the wake watcher runs again once the version is high enough)",
            ),
        ),
        // no answer at all: nothing to check, and the line says which kind of no answer it was (#1866, #1878)
        (
            Support::Unknown(_),
            ClaudeProbe::Missing | ClaudeProbe::Silent | ClaudeProbe::Broken(_),
        ) => r.add(
            Status::Ok,
            format!(
                "harness: {} (the claude on the PATH is the one measured; nothing to check; the wake hook is left as it is)",
                probe.why_not().unwrap_or_default()
            ),
            None,
        ),
        (Support::Unknown(_), ClaudeProbe::Answered(_)) => r.add(
            Status::Warn,
            format!("harness: {}", support.say()),
            Some("run `claude --version` yourself; klatch reads the first x.y.z in its answer"),
        ),
    };
    answered
}

/// The process table (#1629): where no `ps` is at a fixed place (NixOS, Guix) every identity check fails closed, and this
/// says so in one fixed line. Nothing is said when there is one.
/// `check_process_table` for these candidate places of `ps` (a seam: a test names places that have none).
pub(super) fn check_process_table_in(r: &mut Report, candidates: &[&str]) {
    report_process_table(r, klatch::harness::process_table_notice_in(candidates));
}

pub(super) fn report_process_table(r: &mut Report, notice: Option<&'static str>) {
    if let Some(line) = notice {
        r.add(Status::Warn, line, None);
    }
}

pub(super) fn check_session(r: &mut Report) {
    match klatch::member::discover_session() {
        Ok(found) => r.add(
            Status::Ok,
            format!(
                "session: this process runs in the session {}",
                klatch::domain::shown(found.name.as_deref().unwrap_or(&found.session_id))
            ),
            None,
        ),
        Err(_) => r.add(
            Status::Ok,
            "session: not inside a coding-agent session (nothing to check)",
            None,
        ),
    }
}

/// The line for a registry directory that is not there.
pub(super) fn no_registry_line(dir: &Path) -> String {
    format!(
        "registry: no harness registry at {} (Claude Code has not run here)",
        shown_path(dir)
    )
}

pub(super) fn check_registry(r: &mut Report) {
    let Some((registry, domain)) = klatch::member::registry_and_domain() else {
        return;
    };
    if !registry.dir.exists() {
        r.add(Status::Ok, no_registry_line(&registry.dir), None);
        return;
    }
    let found = klatch::harness::list(&registry, &PsTable, domain);
    r.add(
        Status::Ok,
        format!(
            "registry: {} live session(s) (klatch sessions lists them)",
            found.live.len()
        ),
        None,
    );
    check_liveness(r, &found.live, domain);
    if let Some(table) = klatch::harness::channel_flag::read_table() {
        report_channel_flags(r, &found.live, &table);
    }
}

/// A live session launched to load the klatch channel that runs no klatch channel server (#3213).
pub(super) fn report_channel_flags(r: &mut Report, live: &[klatch::harness::Record], table: &str) {
    let pids: Vec<u32> = live.iter().map(|rec| rec.pid).collect();
    for pid in klatch::harness::channel_flag::flagged_without_server(table, &pids) {
        let Some(rec) = live.iter().find(|rec| rec.pid == pid) else {
            continue;
        };
        let who = klatch::domain::shown(rec.name.as_deref().unwrap_or(&rec.session_id));
        r.add(
            Status::Warn,
            format!(
                "session {who} (pid {pid}) was launched with --dangerously-load-development-channels server:klatch but runs no klatch channel server: Claude Code ignored the flag, so it relies on its wake hook alone"
            ),
            Some(
                "if the project has no klatch MCP entry, run `klatch init --channel --name SEAT --yes` there and restart the session; if it has one and the server exited, run /mcp reconnect. init pins KLATCH_NAME: a session whose settings did not pin one is called SEAT after the restart, so asks, claims and @mentions aimed at its old name point at a member that ended",
            ),
        );
    }
}

/// Which layers of the liveness probe (DESIGN section 43) can be read on this machine, tried on the live sessions.
fn check_liveness(r: &mut Report, live: &[klatch::harness::Record], domain: &str) {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let host = klatch::harness::SysHost::standard(Path::new(&home));
    let test = klatch::harness::self_test(live, &PsTable, domain, &host);
    if test.sessions == 0 {
        r.add(
            Status::Ok,
            "liveness: no live session to try the probe on",
            None,
        );
        return;
    }
    let works: Vec<String> = test
        .layers
        .iter()
        .map(|l| format!("{} {}/{}", l.layer, l.readable, test.sessions))
        .collect();
    let line = format!("liveness probe layers readable: {}", works.join(", "));
    let broken = test.broken();
    if broken.is_empty() {
        r.add(Status::Ok, line, None);
        return;
    }
    r.add(
        Status::Warn,
        format!(
            "{line}; unreadable for every session: {} (a Claude Code change to the registry or transcript layout?)",
            broken.join(", ")
        ),
        Some(
            "nothing breaks: an unreadable layer counts as unknown, never as a dead session, and leases fall back on their time limits; report the layer on the klatch tracker (#311)",
        ),
    );
}

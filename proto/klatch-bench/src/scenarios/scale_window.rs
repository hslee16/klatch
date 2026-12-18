//! What a sustained run says while it goes (#2973): per window of time the hook latency, the hooks alive and how many
//! started while the same member's previous one was still running, the failures, the store files, the asks closed so far
//! and the time of the reads of a viewer.

use super::scale_members::percentile;

/// What one command of the run is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Hook,
    Write,
    /// A timed read by a member that only looks: `asks`, `board` or the session digest.
    Probe(&'static str),
}

/// The commands alive and the numbers of the window that is open.
#[derive(Debug, Default)]
pub(super) struct Window {
    done: usize,
    live: usize,
    hooks_live: usize,
    hooks_peak: usize,
    member_hooks: std::collections::HashMap<usize, usize>,
    overlapped: usize,
    hook_ms: Vec<f64>,
    failed: usize,
    locked: usize,
    probes: Vec<(&'static str, f64)>,
    wal_peak: u64,
}

impl Window {
    /// How many commands are alive.
    pub(super) fn live(&self) -> usize {
        self.live
    }

    pub(super) fn started(&mut self, member: usize, kind: Kind) {
        self.live += 1;
        if kind == Kind::Hook {
            let of_member = self.member_hooks.entry(member).or_default();
            self.overlapped += usize::from(*of_member > 0);
            *of_member += 1;
            self.hooks_live += 1;
            self.hooks_peak = self.hooks_peak.max(self.hooks_live);
        }
    }

    pub(super) fn finished(&mut self, member: usize, kind: Kind, ms: f64, failed: Option<&str>) {
        self.live -= 1;
        self.done += 1;
        match kind {
            Kind::Hook => {
                *self.member_hooks.entry(member).or_insert(1) -= 1;
                self.hooks_live -= 1;
                self.hook_ms.push(ms);
            }
            Kind::Probe(name) => self.probes.push((name, ms)),
            Kind::Write => {}
        }
        if let Some(why) = failed {
            self.failed += 1;
            self.locked += usize::from(why.contains("locked") || why.contains("busy"));
        }
    }

    pub(super) fn saw_wal(&mut self, bytes: u64) {
        self.wal_peak = self.wal_peak.max(bytes);
    }

    /// The window's line, and a new window: what is alive stays.
    pub(super) fn close(&mut self) -> String {
        let p = |q| percentile(&self.hook_ms, q);
        let mut line = format!(
            "done={} in_flight={} hooks_in_flight={} hooks_peak={} overlapped={} hooks={} hook_p50_ms={:.0} hook_p95_ms={:.0} hook_p99_ms={:.0} hook_max_ms={:.0} failed={} locked={} wal_peak_bytes={}",
            self.done,
            self.live,
            self.hooks_live,
            self.hooks_peak,
            self.overlapped,
            self.hook_ms.len(),
            p(0.5),
            p(0.95),
            p(0.99),
            p(1.0),
            self.failed,
            self.locked,
            self.wal_peak,
        );
        for (name, ms) in &self.probes {
            line.push_str(&format!(" {name}_ms={ms:.0}"));
        }
        *self = Window {
            live: self.live,
            hooks_live: self.hooks_live,
            hooks_peak: self.hooks_live,
            member_hooks: std::mem::take(&mut self.member_hooks),
            ..Window::default()
        };
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_counts_the_hooks_alive_and_those_that_overlap_their_own_members() {
        let mut w = Window::default();
        w.started(1, Kind::Hook);
        w.started(1, Kind::Hook);
        w.started(2, Kind::Hook);
        w.started(2, Kind::Write);
        w.finished(1, Kind::Hook, 10.0, None);
        assert_eq!(w.live(), 3);
        let line = w.close();
        assert!(
            line.contains(" in_flight=3 hooks_in_flight=2 hooks_peak=3 overlapped=1 "),
            "{line}"
        );
    }

    #[test]
    fn a_window_gives_hook_percentiles_failures_probes_and_the_wal_and_then_starts_again() {
        let mut w = Window::default();
        for (m, ms) in [(1, 10.0), (2, 30.0), (3, 20.0)] {
            w.started(m, Kind::Hook);
            let failed =
                (m == 2).then_some("[klatch] could not read the rooms (database is locked)");
            w.finished(m, Kind::Hook, ms, failed);
        }
        w.started(9, Kind::Write);
        w.finished(9, Kind::Write, 500.0, Some("exit Some(1): no"));
        w.started(0, Kind::Probe("asks"));
        w.finished(0, Kind::Probe("asks"), 42.4, None);
        w.saw_wal(100);
        w.saw_wal(50);
        let line = w.close();
        assert!(line.starts_with("done=5 "), "{line}");
        assert!(
            line.contains(" hooks=3 hook_p50_ms=20 hook_p95_ms=30 hook_p99_ms=30 hook_max_ms=30 "),
            "{line}"
        );
        assert!(line.contains(" failed=2 locked=1 "), "{line}");
        assert!(line.contains(" wal_peak_bytes=100 asks_ms=42"), "{line}");
        let next = w.close();
        assert!(
            next.starts_with("done=0 ") && next.contains(" failed=0 ") && !next.contains("asks_ms"),
            "{next}"
        );
    }
}

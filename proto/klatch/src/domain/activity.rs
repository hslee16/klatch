//! Where a member's wall time went, from the timestamps of its own hook events (#3071): inside a turn (the model and
//! its tools) or between turns. Durations and counts only; a gap whose ends do not say which it was is not counted.

use super::HookRun;

/// What the time between two hook events of one member was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    InTurn,
    BetweenTurns,
}

/// The name a compaction of the member's context is recorded under. It is no harness event: it is only counted.
pub const COMPACTION: &str = "Compaction";

/// The gap between `before` and the event `after` that followed it. A turn starts at a prompt and ends at `Stop`; a
/// gap across a session start or end, or across a turn end that was never reported, is not known.
pub fn gap(before: &str, after: &str) -> Option<Gap> {
    let in_turn = matches!(before, "UserPromptSubmit" | "PostToolUse" | "PreToolUse");
    match after {
        "PostToolUse" | "PreToolUse" | "Stop" if in_turn => Some(Gap::InTurn),
        "UserPromptSubmit" if before == "Stop" => Some(Gap::BetweenTurns),
        _ => None,
    }
}

/// Whether an event moves the point the next gap is measured from. A subagent ending says nothing about the turn of
/// the member it runs under, so it does not; nor does a hook run with no event name (`hook`), which a harness may make
/// in the middle of a turn to fetch mail (#3080). A compaction is a count, not a turn boundary.
pub fn marks_time(event: &str) -> bool {
    !matches!(event, "SubagentStop" | "hook" | COMPACTION)
}

/// A member's time so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivityTime {
    pub in_turn_secs: u64,
    pub between_turns_secs: u64,
    pub tool_calls: u64,
    pub compactions: u64,
}

impl ActivityTime {
    /// The totals over a member's hook runs, or `None` when it was not measured: without a `Stop` hook no turn has an
    /// end, so zeros would read as measured idleness.
    pub fn from_runs(runs: &[HookRun]) -> Option<Self> {
        runs.iter().find(|r| r.event == "Stop" && r.runs > 0)?;
        let sum = |f: fn(&HookRun) -> i64| runs.iter().map(f).sum::<i64>().max(0) as u64;
        let count = |event| sum_runs(runs, event);
        Some(Self {
            in_turn_secs: sum(|r| r.in_turn_secs),
            between_turns_secs: sum(|r| r.between_secs),
            tool_calls: count("PostToolUse"),
            compactions: count(COMPACTION),
        })
    }
}

fn sum_runs(runs: &[HookRun], event: &str) -> u64 {
    let of = runs.iter().filter(|r| r.event == event);
    of.map(|r| r.runs).sum::<i64>().max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compaction_count_does_not_move_the_point_time_is_measured_from() {
        assert!(!marks_time(COMPACTION));
    }
}

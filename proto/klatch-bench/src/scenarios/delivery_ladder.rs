//! The retry ladder of internal delivery tracking (#2769) end to end, on the real binary, with a clock the scenario
//! sets: a DM to an idle watcher member is pointed at again by its own `wake` watcher at 2, 6 and 15 minutes and then
//! the sender hears once; a DM to a member that nothing can wake is told to the sender at 2 minutes; a DM that is read
//! ends its ladder without a line. The sessions are fake ones (a real process and registry record, no model), and the
//! scenario gives up if it ever has more than `MAX_ALIVE` processes under it.

use super::*;
use crate::{FakeHarness, Session};

/// The most processes the scenario may have alive below the bench at once.
const MAX_ALIVE: usize = 50;

pub(super) fn all() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_dm_to_an_idle_member_climbs_the_retry_ladder_and_ends_in_one_line_to_the_sender",
        origin: "#2769",
        layer: "functional",
        run: ladder,
    }]
}

/// How many processes of a `ps -o pid=,ppid=` listing are below `root` (children, grandchildren and so on).
fn descendants(listing: &str, root: u32) -> usize {
    let pairs: Vec<(u32, u32)> = listing
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?))
        })
        .collect();
    let mut found = std::collections::HashSet::from([root]);
    loop {
        let before = found.len();
        found.extend(
            pairs
                .iter()
                .filter(|(_, parent)| found.contains(parent))
                .map(|(pid, _)| *pid)
                .collect::<Vec<_>>(),
        );
        if found.len() == before {
            return before - 1;
        }
    }
}

/// Count the processes below this one and refuse to go on past `MAX_ALIVE`; the fake sessions are killed when their
/// harness is dropped. A listing that cannot be read is an error, never a count of zero.
fn guard(peak: &mut usize) -> Result<(), String> {
    let out = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output()
        .map_err(|e| format!("cannot list processes: {e}"))?;
    check(out.status.success(), "cannot list processes")?;
    let alive = descendants(&String::from_utf8_lossy(&out.stdout), std::process::id());
    *peak = (*peak).max(alive);
    check(
        alive <= MAX_ALIVE,
        format!("aborted: {alive} processes alive, more than {MAX_ALIVE}"),
    )
}

/// Move the session's clock to `T0 + after` and run one look of its wake watcher, which also runs the retry driver.
/// Returns the pointer it printed, or `None` when it found nothing to wake for.
fn wake_at(s: &Session, after: i64, peak: &mut usize) -> Result<Option<String>, String> {
    s.at(T0 + after)?;
    let (quiet, out) = s.klatch(&["wake", "--timeout", "0"])?;
    guard(peak)?;
    if quiet {
        check(out.is_empty(), format!("a quiet watcher printed:\n{out}"))?;
        return Ok(None);
    }
    has(
        &out,
        "alice",
        "the watcher of the recipient names the sender",
    )?;
    Ok(Some(out))
}

/// The sender's next hook at `T0 + after`: it runs the retry driver and prints what it has to tell the sender.
fn hook_at(s: &Session, after: i64, peak: &mut usize) -> Result<String, String> {
    s.at(T0 + after)?;
    let out = s.hook("UserPromptSubmit")?;
    guard(peak)?;
    Ok(out)
}

fn ladder(w: &World) -> Res {
    const ENDED: &str = "was not acted on after 3 tries over 15 minutes";
    let mut peak = 0;
    w.set_clock(T0);
    let harness = FakeHarness::new(w)?;
    // bob and dan run in Claude Code, so their row names the wake watcher; carol has no session, so nothing wakes her
    let alice = harness.start("s-alice", "alice")?;
    let bob = harness.start("s-bob", "bob")?;
    let dan = harness.start("s-dan", "dan")?;
    for s in [&alice, &bob, &dan] {
        s.at(T0)?;
        let (ok, out) = s.klatch(&["join", "lobby"])?;
        check(ok, format!("{} could not join:\n{out}", s.name))?;
    }
    w.ok("carol", &["join", "lobby"])?;
    guard(&mut peak)?;
    // the first run of the driver opens the tracking window; mail posted before it is not tracked
    hook_at(&alice, 0, &mut peak)?;
    for to in ["bob", "carol", "dan"] {
        let (ok, out) = alice.klatch(&["dm", to, "please look at the plan"])?;
        check(ok, format!("dm to {to} failed:\n{out}"))?;
    }

    // the ordinary delivery: each idle watcher member is pointed at its dm once
    for s in [&bob, &dan] {
        check(wake_at(s, 0, &mut peak)?.is_some(), "no first wake")?;
    }
    check(
        wake_at(&bob, 100, &mut peak)?.is_none(),
        "woken again before the first rung",
    )?;

    // rung 1: the watcher members are pointed at it again; nothing can wake carol, so the sender hears now
    check(
        wake_at(&bob, 120, &mut peak)?.is_some(),
        "no wake at 2 minutes",
    )?;
    check(
        wake_at(&dan, 121, &mut peak)?.is_some(),
        "the second member was not woken at 2 minutes",
    )?;
    let told = hook_at(&alice, 130, &mut peak)?;
    has(&told, "carol has no way to be woken while idle", "no path")?;
    check(
        told.matches(ENDED).count() == 1,
        format!("only carol's ladder has ended at 2 minutes:\n{told}"),
    )?;

    // dan reads: his ladder ends there
    dan.at(T0 + 200)?;
    let (ok, out) = dan.klatch(&["read", "dm.alice.dan"])?;
    check(ok, format!("dan could not read:\n{out}"))?;
    guard(&mut peak)?;

    // rungs 2 and 3, each once and only when due
    let mut rewakes = 1;
    for (before, due) in [(340, 360), (880, 900)] {
        check(
            wake_at(&bob, before, &mut peak)?.is_none(),
            format!("woken at {before} s, before the rung at {due} s"),
        )?;
        check(
            wake_at(&bob, due, &mut peak)?.is_some(),
            format!("no wake at {due} s"),
        )?;
        rewakes += 1;
        check(
            wake_at(&dan, due + 1, &mut peak)?.is_none(),
            format!("woken at {due} s for a message already read"),
        )?;
    }

    // the end: one line to the sender about bob, none about dan, then silence on both sides
    let told = hook_at(&alice, 920, &mut peak)?;
    has(&told, "to bob was not acted on", "the end of the ladder")?;
    has(&told, "bob did not act on it", "the cause")?;
    lacks(&told, "to dan", "a read message has no ending line")?;
    let again = hook_at(&alice, 940, &mut peak)?;
    lacks(&again, ENDED, "the sender is told once")?;
    check(
        wake_at(&bob, 2_000, &mut peak)?.is_none(),
        "woken after the ladder ended",
    )?;
    Ok(vec![
        ("rewakes".into(), f64::from(rewakes)),
        ("peak_processes".into(), peak as f64),
    ])
}

#[cfg(test)]
mod tests {
    use super::descendants;

    #[test]
    fn only_the_processes_below_the_root_are_counted() {
        // 10 is the root; 11 and 13 are children, 12 a grandchild; 20 and 21 are someone else's
        let listing =
            "   10     1\n   12    11\n   11    10\n   13    10\n   20     1\n   21    20\n";
        assert_eq!(descendants(listing, 10), 3);
        assert_eq!(descendants(listing, 21), 0);
        assert_eq!(descendants("garbage\n", 10), 0);
    }
}

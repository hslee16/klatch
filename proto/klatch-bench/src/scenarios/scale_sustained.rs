//! Sustained traffic from many members (#2768). `scale_members` fires one burst; this one keeps every member acting on
//! an even schedule for a length of time, across several rooms, so that claims and open asks pile up and the store's
//! write-ahead log is under steady load, and then times the reads. By default it is a few seconds (it runs with the scale
//! layer on path-filtered pull requests and nightly); a measurement run sets the sizes, each one bounded:
//!
//! `KLATCH_SCALE_MEMBERS=300 KLATCH_SCALE_SECS=600 KLATCH_SCALE_PERIOD_MS=5000 klatch-bench --json out.json sustained`
//!
//! It stops itself at `MAX_LIVE` commands alive, so a store that falls behind cannot exhaust the machine's processes. It
//! fails on any failed command, a hook that exits 0 and says it could not read the rooms included. Timings are
//! informational.

use super::scale_members::percentile;
use super::*;
use std::sync::mpsc;
use std::time::Duration;

pub(super) fn all() -> Vec<Scenario> {
    vec![Scenario {
        name: "many_members_keep_acting_for_a_while",
        origin: "#2768",
        layer: "scale",
        run: sustained,
    }]
}

/// A size from the environment: the default when unset or not a number, else held between 1 and `max`.
pub(super) fn bounded(value: Option<&str>, default: u64, max: u64) -> u64 {
    value
        .and_then(|v| v.trim().parse().ok())
        .map_or(default, |n: u64| n.clamp(1, max))
}

fn size(name: &str, default: u64, max: u64) -> u64 {
    bounded(std::env::var(name).ok().as_deref(), default, max)
}

#[derive(Debug, PartialEq)]
enum Action {
    Hook,
    Post,
    Claim,
    Ask,
}

/// The most commands of one run alive at once.
pub(super) const MAX_LIVE: usize = 500;

/// Why the run must stop, if it must.
fn over_cap(live: usize) -> Option<String> {
    (live >= MAX_LIVE).then(|| {
        format!("stopped: {live} commands alive at once, which is arriving faster than finishing")
    })
}

/// What went wrong with one command, if anything. An exit status alone does not show a failed hook.
pub(super) fn failure(hook: bool, code: Option<i32>, stdout: &str, stderr: &str) -> Option<String> {
    if code != Some(0) {
        return Some(format!("exit {code:?}: {}", stderr.trim()));
    }
    // a hook never fails a session: it exits 0 and says what went wrong in its output (#34, #291)
    let said =
        stdout.contains("[klatch] could not ") || stdout.contains("klatch: the store is read-only");
    (hook && said).then(|| stdout.trim().to_string())
}

/// What a member does on its `turn`th action (from 0): mostly a tool-call hook, one in ten a post, one in 25 a claim
/// and one in 50 an ask. Members start at different points of the cycle, so they do not all post at once.
fn action(member: usize, turn: usize) -> Action {
    let k = (turn + member) % 100;
    match () {
        _ if k % 10 == 3 => Action::Post,
        _ if k % 25 == 7 => Action::Claim,
        _ if k % 50 == 11 => Action::Ask,
        _ => Action::Hook,
    }
}

/// The sizes of one run.
struct Plan {
    members: usize,
    rooms: usize,
    secs: u64,
    period_ms: u64,
}

impl Plan {
    fn from_env() -> Plan {
        Plan {
            members: size("KLATCH_SCALE_MEMBERS", 40, MAX_LIVE as u64) as usize,
            rooms: size("KLATCH_SCALE_ROOMS", 4, 100) as usize,
            secs: size("KLATCH_SCALE_SECS", 6, 3600),
            period_ms: size("KLATCH_SCALE_PERIOD_MS", 2000, 60_000),
        }
    }

    /// How many actions the whole run has: each member acts once a period.
    fn actions(&self) -> usize {
        (self.secs * 1000 * self.members as u64 / self.period_ms) as usize
    }

    /// When the `k`th action is due, from the start: the members take turns, evenly spread over the period.
    fn due(&self, k: usize) -> Duration {
        Duration::from_micros(k as u64 * self.period_ms * 1000 / self.members as u64)
    }

    fn room(&self, member: usize) -> String {
        format!("room{}", member % self.rooms)
    }
}

/// One finished command: how long it took, whether it was a hook, and how it ended.
struct Done {
    ms: f64,
    hook: bool,
    failed: Option<String>,
}

fn command(plan: &Plan, k: usize) -> (usize, Vec<String>, bool) {
    let (member, turn) = (k % plan.members, k / plan.members);
    let room = plan.room(member);
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let args = match action(member, turn) {
        Action::Hook => words(&["hook", "--event", "PostToolUse", "--machine-status"]),
        Action::Post => words(&[
            "post",
            &room,
            &format!("progress {turn} from agent{member}"),
        ]),
        Action::Claim => words(&["claim", &room, &format!("src/a{member}/f{turn}.rs")]),
        Action::Ask => words(&["ask", &room, &format!("who knows thing {member}-{turn}")]),
    };
    let hook = args[0] == "hook";
    (member, args, hook)
}

/// How often a long run says where it is, on standard error: what a run that the size guard or a person stops leaves
/// behind.
const PROGRESS_SECS: u64 = 10;

/// One progress line: the finished commands of the last window, those still running, and the store's files.
fn progress(w: &World, at_s: u64, done: &[Done], in_flight: usize) -> String {
    let times: Vec<f64> = done.iter().map(|d| d.ms).collect();
    format!(
        "sustained t={at_s}s done={} in_flight={in_flight} failed={} p95_ms={:.0} max_ms={:.0} wal_bytes={} db_bytes={} dir_bytes={}",
        done.len(),
        done.iter().filter(|d| d.failed.is_some()).count(),
        percentile(&times, 0.95),
        percentile(&times, 1.0),
        file_size(&w.home.join("rooms.db-wal")),
        file_size(&w.home.join("rooms.db")),
        dir_size(&w.home),
    )
}

fn dir_size(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() => dir_size(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            })
            .sum()
    })
}

/// Every action of the plan on its schedule; the finished ones, the latest start after its due time, and the largest
/// write-ahead log seen.
fn drive(w: &World, plan: &Plan) -> Result<(Vec<Done>, f64, u64), String> {
    let wal = w.home.join("rooms.db-wal");
    let (send, receive) = mpsc::channel();
    let (mut done, mut late_ms, mut wal_max) = (Vec::new(), 0.0_f64, 0);
    let start = Instant::now();
    let (mut said_at, mut said_done) = (Duration::ZERO, 0);
    let every = Duration::from_secs(size("KLATCH_SCALE_PROGRESS_SECS", PROGRESS_SECS, 600));
    std::thread::scope(|scope| {
        for k in 0..plan.actions() {
            let due = plan.due(k);
            std::thread::sleep(due.saturating_sub(start.elapsed()));
            late_ms = late_ms.max(start.elapsed().saturating_sub(due).as_secs_f64() * 1000.0);
            done.extend(receive.try_iter());
            if start.elapsed() >= said_at + every {
                said_at = start.elapsed();
                eprintln!(
                    "{}",
                    progress(w, said_at.as_secs(), &done[said_done..], k - done.len())
                );
                said_done = done.len();
            }
            if let Some(why) = over_cap(k - done.len()) {
                return Err(format!(
                    "{why} (after {k} commands, {} s)",
                    start.elapsed().as_secs()
                ));
            }
            wal_max = wal_max.max(file_size(&wal));
            let (member, args, hook) = command(plan, k);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let began = Instant::now();
            let child = w
                .spawn(&format!("agent{member}"), &args)
                .map_err(|e| e.to_string())?;
            let send = send.clone();
            scope.spawn(move || {
                let failed = match child.wait_with_output() {
                    Ok(o) => failure(
                        hook,
                        o.status.code(),
                        &String::from_utf8_lossy(&o.stdout),
                        &String::from_utf8_lossy(&o.stderr),
                    ),
                    Err(e) => Some(e.to_string()),
                };
                let ms = ms(began);
                let _ = send.send(Done { ms, hook, failed });
            });
        }
        Ok(())
    })?;
    done.extend(receive.try_iter());
    wal_max = wal_max.max(file_size(&wal));
    Ok((done, late_ms, wal_max))
}

fn file_size(path: &std::path::Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// Join every member to the shared lobby and to its own room.
fn join_all(w: &World, plan: &Plan) -> Result<(), String> {
    for i in 0..plan.members {
        let name = format!("agent{i}");
        w.ok(&name, &["join", "lobby"])?;
        w.ok(&name, &["join", &plan.room(i)])?;
    }
    Ok(())
}

/// The time and output size of the reads that grow with members, claims and asks, after the traffic.
fn reads(w: &World, metrics: &mut Metrics) -> Result<(), String> {
    let commands: [(&str, &str, &[&str]); 5] = [
        ("who", "viewer", &["who", "lobby"]),
        ("board", "viewer", &["board", "room0"]),
        ("asks", "viewer", &["asks", "room0"]),
        ("read", "viewer", &["read", "room0"]),
        ("digest", "agent0", &["hook", "--event", "SessionStart"]),
    ];
    for (name, who, args) in commands {
        let t = Instant::now();
        let out = w.ok(who, args)?;
        metrics.push((format!("{name}_ms"), ms(t)));
        metrics.push((format!("{name}_bytes"), out.len() as f64));
    }
    Ok(())
}

fn sustained(w: &World) -> Res {
    let plan = Plan::from_env();
    join_all(w, &plan)?;
    let start = Instant::now();
    let (done, late_ms, wal_max) = drive(w, &plan)?;
    let took = start.elapsed().as_secs_f64();
    let failed: Vec<&str> = done.iter().filter_map(|d| d.failed.as_deref()).collect();
    let times = |hook: bool| -> Vec<f64> {
        done.iter()
            .filter(|d| d.hook == hook)
            .map(|d| d.ms)
            .collect()
    };
    let (hooks, writes) = (times(true), times(false));
    check(
        failed.is_empty(),
        format!(
            "{} of {} commands failed, hook p50 {:.0} p95 {:.0} p99 {:.0} max {:.0} ms: {:?}",
            failed.len(),
            done.len(),
            percentile(&hooks, 0.5),
            percentile(&hooks, 0.95),
            percentile(&hooks, 0.99),
            percentile(&hooks, 1.0),
            &failed[..failed.len().min(3)]
        ),
    )?;
    let mut metrics = vec![
        ("members".into(), plan.members as f64),
        ("rooms".into(), plan.rooms as f64),
        ("duration_s".into(), took),
        ("actions".into(), done.len() as f64),
        ("actions_per_s".into(), done.len() as f64 / took),
        ("start_late_max_ms".into(), late_ms),
        ("hook_p50_ms".into(), percentile(&hooks, 0.5)),
        ("hook_p95_ms".into(), percentile(&hooks, 0.95)),
        ("hook_p99_ms".into(), percentile(&hooks, 0.99)),
        ("hook_max_ms".into(), percentile(&hooks, 1.0)),
        ("write_p95_ms".into(), percentile(&writes, 0.95)),
        ("write_max_ms".into(), percentile(&writes, 1.0)),
        (
            "over_1s".into(),
            done.iter().filter(|d| d.ms > 1000.0).count() as f64,
        ),
        ("wal_max_bytes".into(), wal_max as f64),
        (
            "db_bytes".into(),
            file_size(&w.home.join("rooms.db")) as f64,
        ),
    ];
    reads(w, &mut metrics)?;
    Ok(metrics)
}

#[cfg(test)]
mod cap_tests {
    use super::*;

    #[test]
    fn a_run_stops_before_the_live_commands_pass_the_cap() {
        assert_eq!(over_cap(0), None);
        assert_eq!(over_cap(MAX_LIVE - 1), None);
        let said = over_cap(MAX_LIVE).expect("at the cap");
        assert!(said.contains("500 commands"), "{said}");
    }

    #[test]
    fn a_burst_cannot_be_larger_than_the_cap() {
        assert_eq!(bounded(Some("1000"), 100, MAX_LIVE as u64), 500);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_the_default_unless_given_and_is_held_in_bounds() {
        assert_eq!(bounded(None, 40, 1000), 40);
        assert_eq!(bounded(Some("lots"), 40, 1000), 40);
        assert_eq!(bounded(Some("300"), 40, 1000), 300);
        assert_eq!(bounded(Some("0"), 40, 1000), 1);
        assert_eq!(bounded(Some("90000"), 40, 1000), 1000);
    }

    #[test]
    fn most_actions_are_hooks_and_every_kind_happens() {
        let all: Vec<Action> = (0..100)
            .flat_map(|m| (0..100).map(move |t| action(m, t)))
            .collect();
        let count = |a: Action| all.iter().filter(|x| **x == a).count();
        assert_eq!(count(Action::Post), 1000);
        assert_eq!(count(Action::Claim), 400);
        assert_eq!(count(Action::Ask), 200);
        assert_eq!(count(Action::Hook), 8400);
        // members do not all post at the same turn
        assert!((0..10).all(|t| (0..100).any(|m| action(m, t) == Action::Post)));
    }

    #[test]
    fn each_member_acts_once_a_period_spread_evenly() {
        let p = Plan {
            members: 100,
            rooms: 4,
            secs: 60,
            period_ms: 5000,
        };
        assert_eq!(p.actions(), 1200);
        assert_eq!(p.due(0), Duration::ZERO);
        assert_eq!(p.due(1), Duration::from_millis(50));
        assert_eq!(p.due(100), Duration::from_secs(5));
        assert_eq!(p.room(6), "room2");
    }

    #[test]
    fn a_hook_that_exits_0_with_the_failure_line_has_failed() {
        let line = "[klatch] could not read the rooms (the store could not be opened or read); messages may be waiting.";
        assert!(failure(true, Some(0), line, "").is_some());
        assert!(
            failure(
                true,
                Some(0),
                "klatch: the store is read-only, so the lobby is unavailable",
                ""
            )
            .is_some()
        );
        assert_eq!(failure(true, Some(0), "[room lobby] hello", ""), None);
        assert_eq!(failure(true, Some(0), "", ""), None);
    }

    #[test]
    fn a_command_has_failed_when_it_does_not_exit_0_and_says_why() {
        assert_eq!(
            failure(false, Some(1), "", "Error: database is locked\n").as_deref(),
            Some("exit Some(1): Error: database is locked")
        );
        assert!(failure(false, None, "", "").is_some());
        // only a hook's standard output carries the failure line: a read may quote it
        assert_eq!(failure(false, Some(0), "[klatch] could not x", ""), None);
    }

    #[test]
    fn the_sustained_scenario_is_in_the_scale_layer() {
        let s = super::super::all()
            .into_iter()
            .find(|s| s.name == "many_members_keep_acting_for_a_while")
            .expect("registered");
        assert_eq!((s.layer, s.origin), ("scale", "#2768"));
    }
}

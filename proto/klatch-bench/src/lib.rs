//! klatch-bench: scripted scenarios that drive the real `klatch` binary, one temporary store each, with a report
//! and a bug corpus (#262, layers 1 to 3 of the bench). A scenario is a function over a `World`; the runner times it,
//! catches a panic or an error as a failure, and prints a table and a JSON record.

mod harness;
pub mod history;
pub mod hosted;
pub mod jev;
pub mod judge_eval;
pub mod mp;
pub mod mp_run;
pub mod payload_shape;
pub mod pty;
mod scenarios;
pub mod store_stats;
mod world;

#[path = "../../klatch/tests/common/orphan_guard.rs"]
mod orphan_guard;
/// The scratch directory of the tests and of each world, shared with the klatch crate by a path attribute (#995).
#[allow(dead_code)]
#[path = "../../klatch/src/store/test_dir.rs"]
mod test_dir;

pub use harness::{FakeHarness, Session};
pub use scenarios::all;
pub use world::World;

use std::time::Duration;

/// Where a scenario comes from: a ticket (a bug that must not come back) or a run or design section it replays.
pub type Origin = &'static str;

/// What a scenario returns: the numbers it measured, or why it failed.
pub type ScenarioResult = Result<Vec<(String, f64)>, String>;

/// One scripted scenario.
pub struct Scenario {
    pub name: &'static str,
    /// The ticket, run or DESIGN section it is taken from (the bug corpus: a regression names its origin).
    pub origin: Origin,
    /// Which layer of the bench it belongs to: `functional`, `scale` or `fault`.
    pub layer: &'static str,
    pub run: fn(&World) -> ScenarioResult,
}

/// What one scenario did.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub name: String,
    pub origin: String,
    pub layer: String,
    pub passed: bool,
    pub millis: u128,
    /// The failure message when it did not pass.
    pub message: String,
    /// Named numbers the scenario measured (for example the number of processes it started).
    pub metrics: Vec<(String, f64)>,
}

/// Run each scenario in its own fresh world. A returned error or a panic is a failure, not an abort.
pub fn run_scenarios(scenarios: &[Scenario], bin: &std::path::Path) -> Vec<Outcome> {
    scenarios
        .iter()
        .map(|s| {
            let world = World::new(bin);
            let start = std::time::Instant::now();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (s.run)(&world)));
            let millis = millis(start.elapsed());
            // a scenario that passed must also leave a sound store (#621); its time is reported apart
            let checked = std::time::Instant::now();
            let result = match result {
                Ok(Ok(mut m)) => Ok(world.check_integrity().map(|()| {
                    if world.has_store() {
                        m.push((
                            "integrity_ms".into(),
                            checked.elapsed().as_secs_f64() * 1000.0,
                        ));
                    }
                    m
                })),
                other => other,
            };
            let (passed, message, mut metrics) = match result {
                Ok(Ok(m)) => (true, String::new(), m),
                Ok(Err(e)) => (false, e, Vec::new()),
                Err(p) => {
                    let m = p
                        .downcast_ref::<&str>()
                        .map(|s| s.to_string())
                        .or_else(|| p.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "panicked".into());
                    (false, format!("panicked: {m}"), Vec::new())
                }
            };
            metrics.push(("klatch_calls".into(), world.calls() as f64));
            Outcome {
                name: s.name.into(),
                origin: s.origin.into(),
                layer: s.layer.into(),
                passed,
                millis,
                message,
                metrics,
            }
        })
        .collect()
}

/// The outcomes as a table for people: one line per scenario, then a total.
/// What follows a scenario's timings on its line: the timing metrics when it passed, else why it failed.
fn detail(o: &Outcome) -> String {
    if !o.passed {
        return format!("   {}", o.message);
    }
    let shown: Vec<String> = o
        .metrics
        .iter()
        .filter(|(k, _)| k.ends_with("_ms"))
        .map(|(k, v)| format!("{k}={v:.0}"))
        .collect();
    if shown.is_empty() {
        String::new()
    } else {
        format!("   {}", shown.join(" "))
    }
}

/// One line of the table: the verdict, the name, layer and origin, the time, and the detail.
fn table_line(o: &Outcome) -> String {
    format!(
        "{:<5} {:<58} {:<10} {:<10} {:>6} ms{}\n",
        if o.passed { "pass" } else { "FAIL" },
        o.name,
        o.layer,
        o.origin,
        o.millis,
        detail(o)
    )
}

pub fn table(outcomes: &[Outcome]) -> String {
    let mut out: String = outcomes.iter().map(table_line).collect();
    let passed = outcomes.iter().filter(|o| o.passed).count();
    let failed: Vec<&str> = outcomes
        .iter()
        .filter(|o| !o.passed)
        .map(|o| o.name.as_str())
        .collect();
    // The names follow the counts, so a run that failed once and passed on the rerun still says which scenario (#701);
    // the "N passed, N failed" prefix is what pr-sweep reads.
    let named = if failed.is_empty() {
        String::new()
    } else {
        format!(" (failed: {})", failed.join(", "))
    };
    out.push_str(&format!(
        "{passed} passed, {} failed{named}\n",
        failed.len()
    ));
    out
}

/// The outcomes as a JSON record, one object per scenario, with the klatch binary version and a timestamp.
pub fn to_json(outcomes: &[Outcome], bin_version: &str, now: u64) -> String {
    let list: Vec<serde_json::Value> = outcomes
        .iter()
        .map(|o| {
            let metrics: serde_json::Map<String, serde_json::Value> = o
                .metrics
                .iter()
                .map(|(k, v)| (k.clone(), serde_json::json!(v)))
                .collect();
            serde_json::json!({
                "name": o.name, "origin": o.origin, "layer": o.layer, "passed": o.passed,
                "millis": o.millis, "message": o.message, "metrics": metrics,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "klatch": bin_version, "time": now, "scenarios": list,
    }))
    .expect("a JSON record serialises")
}

/// How one timing metric compares with its recorded baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct Budget {
    pub scenario: String,
    pub metric: String,
    pub value: f64,
    /// The recorded baseline, if there is one.
    pub baseline: Option<f64>,
    /// The most the metric may take before it counts as a regression.
    pub limit: Option<f64>,
    pub status: BudgetStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetStatus {
    Ok,
    /// Beyond the allowed factor over the baseline: the only status that fails the check.
    Regression,
    /// No baseline for it yet.
    New,
}

/// Compare every timing metric (a name ending in `_ms`) of every passing scenario with the baseline
/// (`{"<scenario>": {"<metric>": <ms>}}`). A metric may take `factor` times its baseline, but never less than
/// `floor_ms`, so a fast metric on a slow runner is not a regression.
pub fn check_budgets(
    outcomes: &[Outcome],
    baseline: &serde_json::Value,
    factor: f64,
    floor_ms: f64,
) -> Vec<Budget> {
    let mut out = Vec::new();
    for o in outcomes.iter().filter(|o| o.passed) {
        for (metric, value) in o.metrics.iter().filter(|(k, _)| history::is_timing(k)) {
            let recorded = baseline
                .get(&o.name)
                .and_then(|m| m.get(metric))
                .and_then(serde_json::Value::as_f64);
            let limit = recorded.map(|b| (b * factor).max(floor_ms));
            let status = match limit {
                None => BudgetStatus::New,
                Some(l) if *value > l => BudgetStatus::Regression,
                Some(_) => BudgetStatus::Ok,
            };
            out.push(Budget {
                scenario: o.name.clone(),
                metric: metric.clone(),
                value: *value,
                baseline: recorded,
                limit,
                status,
            });
        }
    }
    out
}

/// The budget comparison as text, one line per metric and a total.
pub fn format_budgets(budgets: &[Budget]) -> String {
    let mut out = String::new();
    for b in budgets {
        let verdict = match b.status {
            BudgetStatus::Ok => "ok",
            BudgetStatus::Regression => "REGRESSION",
            BudgetStatus::New => "new (no baseline)",
        };
        out.push_str(&format!(
            "{:<10} {:<42} {:<14} {:>9.1} ms (baseline {}, limit {})\n",
            verdict,
            b.scenario,
            b.metric,
            b.value,
            b.baseline.map_or("-".to_string(), |v| format!("{v:.1}")),
            b.limit.map_or("-".to_string(), |v| format!("{v:.1}")),
        ));
    }
    let regressions = budgets
        .iter()
        .filter(|b| b.status == BudgetStatus::Regression)
        .count();
    out.push_str(&format!(
        "{regressions} regression{}\n",
        if regressions == 1 { "" } else { "s" }
    ));
    out
}

/// The baseline record for these outcomes: each timing metric as measured.
pub fn baseline_of(outcomes: &[Outcome]) -> serde_json::Value {
    let mut all = serde_json::Map::new();
    for o in outcomes.iter().filter(|o| o.passed) {
        let timings: serde_json::Map<String, serde_json::Value> = o
            .metrics
            .iter()
            .filter(|(k, _)| history::is_timing(k))
            .map(|(k, v)| (k.clone(), serde_json::json!(v)))
            .collect();
        if !timings.is_empty() {
            all.insert(o.name.clone(), serde_json::Value::Object(timings));
        }
    }
    serde_json::Value::Object(all)
}

/// `cargo build -q` for `crate_args` (the package and its features), in `profile`, into `dir`.
fn cargo_build_args(crate_args: &[&str], profile: &str, dir: &std::path::Path) -> Vec<String> {
    let mut args: Vec<String> = ["build", "-q"]
        .iter()
        .chain(crate_args)
        .map(|a| a.to_string())
        .collect();
    if profile == "release" {
        args.push("--release".into());
    }
    args.push("--target-dir".into());
    args.push(dir.display().to_string());
    args
}

/// The cargo arguments that build the test-clock binary in the same profile as the running bench: a release bench that
/// built a debug binary would then run whatever stale release binary was left in the directory (#729).
fn build_args(profile: &str, dir: &std::path::Path) -> Vec<String> {
    cargo_build_args(&["-p", "klatch", "--features", "test-clock"], profile, dir)
}

/// The cargo arguments that build klatch with its default features and no test clock into the workspace's own target
/// directory. Run only when the workspace's binary is missing or older than klatch's sources (see
/// `workspace_binary_is_fresh`): a workspace build compiles klatch with the features its other crates ask for, a `-p
/// klatch` build with the defaults, and the second relinks `target/debug/klatch` under any test that spawns it (#1789).
fn plain_build_args(profile: &str, target: &std::path::Path) -> Vec<String> {
    cargo_build_args(&["-p", "klatch"], profile, target)
}

/// The cargo arguments that build `klatch-server` as shipped (no test clock: the channel never reads it) in the same
/// profile as the running bench, into its own target directory so it never meets the klatch copies (#1078).
fn server_build_args(profile: &str, dir: &std::path::Path) -> Vec<String> {
    cargo_build_args(&["-p", "klatch-server"], profile, dir)
}

/// Where the running bench sits in the cargo target directory.
struct BuildLayout {
    /// The profile directory (`target/debug` or `target/release`).
    profile: std::path::PathBuf,
    /// The target directory above it.
    target: std::path::PathBuf,
    /// The profile's name, `debug` when it has none.
    name: String,
}

impl BuildLayout {
    /// The profile directory is the nearest ancestor of the running executable with that name; the executable can sit
    /// several levels below it, and where depends on the cargo version.
    fn of_running_bench() -> Result<BuildLayout, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let profile = exe
            .ancestors()
            .find(|d| {
                matches!(
                    d.file_name().and_then(|n| n.to_str()),
                    Some("debug" | "release")
                )
            })
            .ok_or("could not find the cargo profile directory above the running executable")?
            .to_path_buf();
        let target = profile.parent().ok_or("no target directory")?.to_path_buf();
        let name = profile
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("debug")
            .to_string();
        Ok(BuildLayout {
            profile,
            target,
            name,
        })
    }
}

/// The file name of a binary of this package on this platform.
fn exe_name(bin: &str) -> String {
    if cfg!(windows) {
        format!("{bin}.exe")
    } else {
        bin.to_string()
    }
}

/// Run cargo with `args`; an error naming `built` when it fails.
fn run_cargo(args: Vec<String>, built: &std::path::Path) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        return Ok(());
    }
    Err(format!(
        "could not build {} (cargo {status}; its own error is printed above)",
        built.display()
    ))
}

/// Runs `build` under an exclusive file lock (so no two threads or processes build at once) and returns a private copy
/// of the binary it produced, named by its content and renamed into place atomically. Cargo removes and re-links the
/// built binary on every build, even a fresh one, so a test that had been handed the built path could find it gone
/// while another test or test binary was rebuilding (#752). The copy is never touched by cargo.
fn obtain_binary(
    dir: &std::path::Path,
    built: &std::path::Path,
    build: impl FnOnce() -> Result<(), String>,
) -> Result<std::path::PathBuf, String> {
    obtain_binary_pruning(dir, built, build, remove_file)
}

fn remove_file(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

/// How many content-named copies (the current one included) stay in `bench-bin` (#1026).
const KEEP_COPIES: usize = 3;

/// Removes old `klatch-<hash>` copies from `dir`, keeping the newest `keep` by modification time and always keeping
/// `current`. Best effort: any failure is logged to stderr and the rest carries on, since a stale copy costs only disk.
fn prune_copies(
    dir: &std::path::Path,
    current: &std::path::Path,
    keep: usize,
    remove: impl Fn(&std::path::Path) -> std::io::Result<()>,
) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!(
                "klatch-bench: could not list {} to prune ({e})",
                dir.display()
            );
            return;
        }
    };
    let mut copies: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("klatch-"))
        .filter_map(|e| {
            let modified = e.metadata().and_then(|m| m.modified()).ok()?;
            Some((modified, e.path()))
        })
        .collect();
    copies.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, path) in copies.into_iter().skip(keep) {
        if path == current {
            continue;
        }
        if let Err(e) = remove(&path) {
            eprintln!("klatch-bench: could not prune {} ({e})", path.display());
        }
    }
}

fn obtain_binary_pruning(
    dir: &std::path::Path,
    built: &std::path::Path,
    build: impl FnOnce() -> Result<(), String>,
    remove: impl Fn(&std::path::Path) -> std::io::Result<()>,
) -> Result<std::path::PathBuf, String> {
    use std::hash::{Hash, Hasher};
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".build.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    // The lock is released when `lock` drops, on every exit path.
    build()?;
    let bytes =
        std::fs::read(built).map_err(|e| format!("could not build {} ({e})", built.display()))?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let name = format!(
        "klatch-{:016x}{}",
        hasher.finish(),
        if cfg!(windows) { ".exe" } else { "" }
    );
    let stable = dir.join(name);
    if !stable.exists() {
        let tmp = dir.join(format!(".tmp-{}", std::process::id()));
        std::fs::copy(built, &tmp).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &stable).map_err(|e| e.to_string())?;
    }
    prune_copies(dir, &stable, KEEP_COPIES, remove);
    Ok(stable)
}

/// The klatch binary the workspace builds, next to the test or bench executable's directory. Builds it with cargo
/// when it is missing (running only this crate's tests does not build the other crates' binaries).
/// Built once per process; every later call returns the same private copy.
pub fn find_binary() -> Result<std::path::PathBuf, String> {
    static BINARY: std::sync::OnceLock<Result<std::path::PathBuf, String>> =
        std::sync::OnceLock::new();
    BINARY.get_or_init(build_binary).clone()
}

/// The klatch binary of the workspace's own build (default features, no test clock), as a private copy (see
/// `find_binary`), for tests that do not move klatch's clock. After a workspace build (`cargo test --workspace`, nextest)
/// the binary is there and newer than klatch's sources, and then cargo is not run at all: before #1789 it ran a `cargo
/// build -p klatch` whose features differed from the workspace's and relinked `target/debug/klatch` while other tests
/// spawned it (ENOENT), and #1353's second compile of klatch is avoided too. Only a missing or stale binary (this crate's
/// tests run alone, or klatch edited since) is built, as before. The binary must not be a test-clock build.
pub fn find_plain_binary() -> Result<std::path::PathBuf, String> {
    static BINARY: std::sync::OnceLock<Result<std::path::PathBuf, String>> =
        std::sync::OnceLock::new();
    BINARY.get_or_init(build_plain_binary).clone()
}

/// The `klatch-server` binary the workspace builds, as a private copy (see `find_binary`). Built on first use, so a
/// bench run that selects no channel scenario never builds it (#1078).
pub fn find_server_binary() -> Result<std::path::PathBuf, String> {
    static BINARY: std::sync::OnceLock<Result<std::path::PathBuf, String>> =
        std::sync::OnceLock::new();
    BINARY.get_or_init(build_server_binary).clone()
}

fn build_server_binary() -> Result<std::path::PathBuf, String> {
    let layout = BuildLayout::of_running_bench()?;
    let dir = layout.target.join("bench-bin-server");
    let built = dir.join(&layout.name).join(exe_name("klatch-server"));
    let args = server_build_args(&layout.name, &dir);
    obtain_binary(&dir, &built, || run_cargo(args, &built))
}

/// `klatch-server` with the test clock, for the daemon a keyless worker talks to (#2853): the world moves the clock,
/// and the daemon is the process that decides whether a credential has expired.
pub fn find_daemon_binary() -> Result<std::path::PathBuf, String> {
    static BINARY: std::sync::OnceLock<Result<std::path::PathBuf, String>> =
        std::sync::OnceLock::new();
    BINARY.get_or_init(build_daemon_binary).clone()
}

fn build_daemon_binary() -> Result<std::path::PathBuf, String> {
    let layout = BuildLayout::of_running_bench()?;
    let dir = layout.target.join("bench-bin-daemon");
    let built = dir.join(&layout.name).join(exe_name("klatch-server"));
    let crates = ["-p", "klatch-server", "--features", "klatch/test-clock"];
    let args = cargo_build_args(&crates, &layout.name, &dir);
    obtain_binary(&dir, &built, || run_cargo(args, &built))
}

/// The inputs of klatch's binary: its sources, its manifest, its build script and the workspace lock file.
fn klatch_inputs() -> Vec<std::path::PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = vec![
        root.join("klatch/Cargo.toml"),
        root.join("klatch/build.rs"),
        root.join("Cargo.lock"),
    ];
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for e in read.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    walk(&root.join("klatch/src"), &mut files);
    files
}

/// Whether the workspace's klatch binary exists and is at least as new as every one of `inputs` (a missing input is
/// ignored). A stale or absent binary is built; a fresh one is used as it stands (#1789).
fn workspace_binary_is_fresh(bin: &std::path::Path, inputs: &[std::path::PathBuf]) -> bool {
    let Ok(built) = std::fs::metadata(bin).and_then(|m| m.modified()) else {
        return false;
    };
    inputs.iter().all(|i| {
        std::fs::metadata(i)
            .and_then(|m| m.modified())
            .map(|t| t <= built)
            .unwrap_or(true)
    })
}

/// The error for a binary whose `--version` says it is a test-clock build, `None` for a plain one.
fn test_clock_complaint(bin: &std::path::Path, version: &str) -> Option<String> {
    version.contains("test-clock").then(|| {
        format!(
            "{} is a test-clock build ({version}), not the plain binary: a build of klatch with --features test-clock \
             last wrote it; build the workspace again",
            bin.display()
        )
    })
}

fn build_plain_binary() -> Result<std::path::PathBuf, String> {
    let layout = BuildLayout::of_running_bench()?;
    // Only the copies and the lock live here; the binary is the workspace's, in `target/<profile>`.
    let dir = layout.target.join("bench-bin-plain");
    let built = layout.profile.join(exe_name("klatch"));
    let args = plain_build_args(&layout.name, &layout.target);
    let inputs = klatch_inputs();
    let bin = obtain_binary(&dir, &built, || {
        if workspace_binary_is_fresh(&built, &inputs) {
            Ok(())
        } else {
            run_cargo(args, &built)
        }
    })?;
    let version = std::process::Command::new(&bin)
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .map_err(|e| e.to_string())?;
    match test_clock_complaint(&bin, &version) {
        Some(e) => Err(e),
        None => Ok(bin),
    }
}

/// Runs `build` unless `built` exists and is newer than every one of `inputs` (see `workspace_binary_is_fresh`). Used
/// for `bench-bin`, which only `build_args` ever writes, so a fresh binary there has the right features.
fn build_unless_fresh(
    built: &std::path::Path,
    inputs: &[std::path::PathBuf],
    build: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if workspace_binary_is_fresh(built, inputs) && built.exists() {
        Ok(())
    } else {
        build()
    }
}

fn build_binary() -> Result<std::path::PathBuf, String> {
    let layout = BuildLayout::of_running_bench()?;
    // The bench drives a test build (`--features test-clock`, which lets it set klatch's clock), built into its own
    // target directory so it never replaces the normal debug binary.
    let dir = layout.target.join("bench-bin");
    let built = dir.join(&layout.name).join(exe_name("klatch"));
    let args = build_args(&layout.name, &dir);
    let inputs = klatch_inputs();
    let bin = obtain_binary(&dir, &built, || {
        build_unless_fresh(&built, &inputs, || run_cargo(args, &built))
    })?;
    let version = std::process::Command::new(&bin)
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .map_err(|e| e.to_string())?;
    if !version.contains("test-clock") {
        return Err(format!(
            "{} is not a test-clock build: {version}",
            bin.display()
        ));
    }
    Ok(bin)
}

/// The elapsed time of a run, for tests.
pub fn millis(d: Duration) -> u128 {
    d.as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(_w: &World) -> ScenarioResult {
        Ok(vec![("things".into(), 3.0)])
    }
    fn bad(_w: &World) -> ScenarioResult {
        Err("expected 2 got 3".into())
    }
    fn boom(_w: &World) -> ScenarioResult {
        panic!("it blew up")
    }

    fn sample() -> Vec<Scenario> {
        vec![
            Scenario {
                name: "good",
                origin: "#1",
                layer: "functional",
                run: ok,
            },
            Scenario {
                name: "bad",
                origin: "#2",
                layer: "functional",
                run: bad,
            },
            Scenario {
                name: "boom",
                origin: "#3",
                layer: "fault",
                run: boom,
            },
        ]
    }

    fn bin() -> std::path::PathBuf {
        std::path::PathBuf::from("/nonexistent/klatch")
    }

    /// A stand-in for cargo's uplift, which removes the binary and links a fresh one in (#752).
    fn fake_uplift(bin: &std::path::Path, content: &str, slow: Duration) {
        let _ = std::fs::remove_file(bin);
        std::thread::sleep(slow);
        std::fs::write(bin, content).unwrap();
    }

    #[test]
    fn a_binary_in_use_survives_a_later_rebuild_that_removes_the_built_one() {
        let tmp = crate::test_dir::TestDir::new("752-a");
        let dir = tmp.join("bench-bin");
        std::fs::create_dir_all(&tmp).unwrap();
        let bin = tmp.join("klatch");
        let first = obtain_binary(&dir, &bin, || {
            fake_uplift(&bin, "v1", Duration::ZERO);
            Ok(())
        })
        .unwrap();
        let (in_build_tx, in_build_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let (dir2, bin2) = (dir.clone(), bin.clone());
        let second = std::thread::spawn(move || {
            obtain_binary(&dir2, &bin2, || {
                let _ = std::fs::remove_file(&bin2);
                in_build_tx.send(()).unwrap();
                go_rx.recv().unwrap();
                std::fs::write(&bin2, "v2").unwrap();
                Ok(())
            })
        });
        // The rebuild has removed the built file and has not yet written the new one.
        in_build_rx.recv().unwrap();
        assert!(!bin.exists());
        assert!(first.exists(), "the binary in use vanished mid-rebuild");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "v1");
        go_tx.send(()).unwrap();
        let second = second.join().unwrap().unwrap();
        assert!(first.exists() && second.exists() && first != second);
    }

    #[test]
    fn builds_are_serialised_so_none_overlaps_another() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let tmp = crate::test_dir::TestDir::new("752-b");
        let dir = tmp.join("bench-bin");
        std::fs::create_dir_all(&tmp).unwrap();
        let bin = tmp.join("klatch");
        let running = std::sync::Arc::new(AtomicUsize::new(0));
        let overlaps = std::sync::Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let (dir, bin) = (dir.clone(), bin.clone());
                let (running, overlaps) = (running.clone(), overlaps.clone());
                std::thread::spawn(move || {
                    obtain_binary(&dir, &bin, || {
                        if running.fetch_add(1, SeqCst) != 0 {
                            overlaps.fetch_add(1, SeqCst);
                        }
                        fake_uplift(&bin, "v1", Duration::from_millis(60));
                        running.fetch_sub(1, SeqCst);
                        Ok(())
                    })
                    .unwrap()
                })
            })
            .collect();
        let paths: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(overlaps.load(SeqCst), 0);
        // Same content, same private copy: nothing accumulates.
        assert!(paths.iter().all(|p| p == &paths[0] && p.exists()));
    }

    fn aged_copy(dir: &std::path::Path, name: &str, age_secs: u64) -> std::path::PathBuf {
        let p = dir.join(name);
        let f = std::fs::File::create(&p).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(age_secs))
            .unwrap();
        p
    }

    fn fake_build(bin: &std::path::Path) -> impl FnOnce() -> Result<(), String> + '_ {
        move || {
            fake_uplift(bin, "current", Duration::ZERO);
            Ok(())
        }
    }

    #[test]
    fn old_copies_beyond_the_cap_are_pruned_and_the_newest_and_current_stay() {
        let tmp = crate::test_dir::TestDir::new("1026-a");
        let dir = tmp.join("bench-bin");
        std::fs::create_dir_all(&dir).unwrap();
        let bin = tmp.join("klatch");
        let old: Vec<_> = (0..5)
            .map(|i| aged_copy(&dir, &format!("klatch-old{i}"), 1000 + i * 100))
            .collect();
        let cur = obtain_binary(&dir, &bin, fake_build(&bin)).unwrap();
        // The current copy is newest; the two newest old ones stay with it.
        let kept = [&cur, &old[0], &old[1], &dir.join(".build.lock")].map(|p| p.exists());
        assert_eq!(kept, [true; 4]);
        assert!(
            old[2..].iter().all(|p| !p.exists()),
            "old copies not pruned"
        );
    }

    #[test]
    fn the_current_copy_is_never_pruned_even_when_it_is_the_oldest() {
        let tmp = crate::test_dir::TestDir::new("1026-b");
        let dir = tmp.join("bench-bin");
        std::fs::create_dir_all(&dir).unwrap();
        let cur = aged_copy(&dir, "klatch-cur", 9999);
        for i in 0..5 {
            aged_copy(&dir, &format!("klatch-new{i}"), 10 + i);
        }
        prune_copies(&dir, &cur, 3, remove_file);
        assert!(cur.exists());
        assert!(dir.join("klatch-new0").exists() && dir.join("klatch-new2").exists());
        assert!(!dir.join("klatch-new3").exists() && !dir.join("klatch-new4").exists());
    }

    #[test]
    fn a_prune_error_does_not_fail_the_build() {
        let tmp = crate::test_dir::TestDir::new("1026-c");
        let dir = tmp.join("bench-bin");
        std::fs::create_dir_all(&dir).unwrap();
        let bin = tmp.join("klatch");
        for i in 0..5 {
            aged_copy(&dir, &format!("klatch-old{i}"), 1000 + i);
        }
        let got = obtain_binary_pruning(&dir, &bin, fake_build(&bin), |_| {
            Err(std::io::Error::other("denied"))
        })
        .unwrap();
        assert!(got.exists());
    }

    #[test]
    fn a_missing_directory_to_prune_does_not_panic() {
        let tmp = crate::test_dir::TestDir::new("1026-d");
        prune_copies(&tmp.join("none"), &tmp.join("klatch-x"), 3, remove_file);
    }

    #[test]
    fn a_failed_build_is_an_error_not_a_missing_file() {
        let tmp = crate::test_dir::TestDir::new("752-c");
        std::fs::create_dir_all(&tmp).unwrap();
        let err =
            obtain_binary(&tmp.join("bench-bin"), &tmp.join("klatch"), || Ok(())).unwrap_err();
        assert!(err.contains("could not build"), "{err}");
    }

    #[test]
    fn every_scenario_is_reported_even_when_one_fails_or_panics() {
        assert_eq!(run_scenarios(&sample(), &bin()).len(), 3);
    }

    #[test]
    fn a_passing_scenario_reports_its_metrics_and_the_klatch_calls_the_runner_counted() {
        let out = run_scenarios(&sample(), &bin());
        assert!(out[0].passed && out[0].message.is_empty());
        let metrics = vec![
            ("things".to_string(), 3.0),
            ("klatch_calls".to_string(), 0.0),
        ];
        assert_eq!(out[0].metrics, metrics);
    }

    #[test]
    fn a_failing_scenario_reports_why() {
        let out = run_scenarios(&sample(), &bin());
        assert!(!out[1].passed && out[1].message.contains("expected 2 got 3"));
    }

    #[test]
    fn a_panicking_scenario_is_reported_as_a_failure_with_the_panic_message() {
        let out = run_scenarios(&sample(), &bin());
        assert!(
            !out[2].passed && out[2].message.contains("it blew up"),
            "{:?}",
            out[2]
        );
    }

    #[test]
    fn each_outcome_carries_the_scenarios_name_origin_and_layer() {
        let out = run_scenarios(&sample(), &bin());
        assert_eq!(
            (
                out[1].name.as_str(),
                out[1].origin.as_str(),
                out[1].layer.as_str()
            ),
            ("bad", "#2", "functional")
        );
    }

    fn sample_table() -> String {
        table(&run_scenarios(&sample(), &bin()))
    }

    #[test]
    fn the_table_has_a_line_per_scenario_with_its_verdict_and_origin() {
        let t = sample_table();
        assert!(
            t.contains("good") && t.contains("bad") && t.contains("boom"),
            "{t}"
        );
        assert!(t.contains("pass") && t.contains("FAIL"), "{t}");
        assert!(t.contains("#2"), "the origin is shown: {t}");
    }

    #[test]
    fn the_table_ends_with_a_total() {
        assert!(sample_table().contains("1 passed, 2 failed"));
    }

    #[test]
    fn the_total_names_each_failed_scenario_so_a_one_line_log_says_which() {
        let t = sample_table();
        let last = t.lines().last().expect("a total line");
        assert_eq!(last, "1 passed, 2 failed (failed: bad, boom)", "{t}");
    }

    #[test]
    fn a_clean_total_keeps_the_plain_form_the_sweep_reads() {
        let out = run_scenarios(&sample()[..1], &bin());
        assert_eq!(table(&out).lines().last(), Some("1 passed, 0 failed"));
    }

    fn sample_json() -> serde_json::Value {
        let json = to_json(&run_scenarios(&sample(), &bin()), "klatch 0.1.0", 1234);
        serde_json::from_str(&json).expect("valid JSON")
    }

    #[test]
    fn the_json_record_names_the_binary_version_and_the_time() {
        let v = sample_json();
        assert_eq!(v["klatch"], "klatch 0.1.0");
        assert_eq!(v["time"], 1234);
    }

    #[test]
    fn the_json_record_lists_every_scenario_with_its_verdict_and_metrics() {
        let v = sample_json();
        let list = v["scenarios"].as_array().unwrap();
        let seen = (
            list.len(),
            list[0]["name"].clone(),
            list[0]["metrics"]["things"].clone(),
            list[1]["passed"].clone(),
        );
        assert_eq!(
            seen,
            (
                3,
                serde_json::json!("good"),
                serde_json::json!(3.0),
                serde_json::json!(false)
            )
        );
    }

    #[test]
    fn every_scenario_has_a_unique_name_an_origin_and_a_known_layer() {
        let all = all();
        assert!(
            all.len() >= 10,
            "the bench has only {} scenarios",
            all.len()
        );
        let mut names: Vec<_> = all.iter().map(|s| s.name).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before, "duplicate scenario names");
        for s in &all {
            assert!(!s.origin.is_empty(), "{} has no origin", s.name);
            assert!(
                ["functional", "scale", "fault"].contains(&s.layer),
                "{}: {}",
                s.name,
                s.layer
            );
        }
    }

    // Not run by `cargo test` (so not in CI): the bench is a local tool. Run it with `cargo run -p klatch-bench` or
    // `cargo test -p klatch-bench -- --ignored`.
    #[test]
    #[ignore = "the bench runs locally, not in CI"]
    fn the_whole_bench_passes_against_the_real_binary() {
        let bin = find_binary().expect("the klatch binary");
        let out = run_scenarios(&all(), &bin);
        let failed: Vec<_> = out.iter().filter(|o| !o.passed).collect();
        assert!(failed.is_empty(), "{}", table(&out));
    }

    #[test]
    fn the_store_check_time_is_not_a_budget_baseline_or_history_metric() {
        let o = [timed("s", &[("integrity_ms", 2.0), ("hook_ms", 5.0)], true)];
        let budgets = check_budgets(&o, &serde_json::json!({}), 3.0, 200.0);
        assert_eq!(budgets.len(), 1, "{budgets:?}");
        assert_eq!(budgets[0].metric, "hook_ms");
        assert_eq!(baseline_of(&o), serde_json::json!({"s": {"hook_ms": 5.0}}));
        let timing = ["integrity_ms", "hook_ms", "klatch_calls"].map(history::is_timing);
        assert_eq!(timing, [false, true, false]);
    }

    /// The scenarios where a latency is the point report it (run with `--ignored`, against the real binary).
    #[test]
    #[ignore = "the bench runs locally, not in CI"]
    fn the_latency_scenarios_report_their_timings() {
        let wanted: &[(&str, &[&str])] = &[
            (
                "a_session_start_with_a_big_board",
                &["session_start_hook_ms"],
            ),
            ("a_long_digest_stays_under", &["digest_hook_ms"]),
            ("a_claimed_path_stops_a_second_editor", &["claim_block_ms"]),
            ("an_idle_session_is_woken_by_a_pointer", &["wake_ms"]),
            ("new_session_joins_without_flood", &["session_start_ms"]),
            (
                "post_tool_use_hook_prints_json_context",
                &["post_tool_use_ms"],
            ),
            ("first_opens_race", &["race_ms"]),
            ("old_databases_migrate", &["migrate_ms"]),
            ("rotating_the_key_keeps_every_message", &["rotate_ms"]),
            (
                "a_backup_is_encrypted",
                &["backup_ms", "restore_ms", "export_ms"],
            ),
        ];
        let bin = find_binary().expect("the klatch binary");
        for (name, metrics) in wanted {
            let chosen: Vec<_> = all()
                .into_iter()
                .filter(|s| s.name.contains(name))
                .collect();
            assert_eq!(chosen.len(), 1, "{name} matches {} scenarios", chosen.len());
            let out = run_scenarios(&chosen, &bin);
            assert!(out[0].passed, "{name}: {}", out[0].message);
            for m in *metrics {
                assert!(
                    out[0].metrics.iter().any(|(k, _)| k == m),
                    "{name} does not report {m}: {:?}",
                    out[0].metrics
                );
            }
        }
    }

    fn timed(name: &str, metrics: &[(&str, f64)], passed: bool) -> Outcome {
        Outcome {
            name: name.into(),
            origin: "#1".into(),
            layer: "scale".into(),
            passed,
            millis: 1,
            message: String::new(),
            metrics: metrics.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        }
    }

    #[test]
    fn a_metric_within_the_factor_over_its_baseline_is_ok_and_beyond_it_is_a_regression() {
        let base = serde_json::json!({"board": {"board_ms": 100.0}});
        let ok = check_budgets(
            &[timed("board", &[("board_ms", 290.0)], true)],
            &base,
            3.0,
            50.0,
        );
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].status, BudgetStatus::Ok);
        assert_eq!((ok[0].baseline, ok[0].limit), (Some(100.0), Some(300.0)));
        let bad = check_budgets(
            &[timed("board", &[("board_ms", 301.0)], true)],
            &base,
            3.0,
            50.0,
        );
        assert_eq!(bad[0].status, BudgetStatus::Regression);
    }

    #[test]
    fn the_floor_protects_a_fast_metric_on_a_slow_runner() {
        let base = serde_json::json!({"quick": {"quick_ms": 5.0}});
        let r = check_budgets(
            &[timed("quick", &[("quick_ms", 150.0)], true)],
            &base,
            3.0,
            200.0,
        );
        assert_eq!(
            r[0].status,
            BudgetStatus::Ok,
            "150 ms is under the 200 ms floor"
        );
        assert_eq!(r[0].limit, Some(200.0));
    }

    #[test]
    fn a_metric_with_no_baseline_is_new_and_other_metrics_are_ignored() {
        let base = serde_json::json!({});
        let r = check_budgets(
            &[timed(
                "s",
                &[
                    ("fresh_ms", 10.0),
                    ("klatch_calls", 88.0),
                    ("members", 150.0),
                ],
                true,
            )],
            &base,
            3.0,
            50.0,
        );
        assert_eq!(r.len(), 1, "only the _ms metric is a budget: {r:?}");
        assert_eq!(r[0].status, BudgetStatus::New);
        assert_eq!(r[0].baseline, None);
    }

    #[test]
    fn a_failed_scenario_has_no_budget_check() {
        let r = check_budgets(
            &[timed("s", &[("a_ms", 10.0)], false)],
            &serde_json::json!({}),
            3.0,
            50.0,
        );
        assert!(r.is_empty());
    }

    #[test]
    fn the_baseline_record_keeps_only_timing_metrics_of_passing_scenarios() {
        let b = baseline_of(&[
            timed("board", &[("board_ms", 12.0), ("members", 150.0)], true),
            timed("broken", &[("x_ms", 1.0)], false),
        ]);
        assert_eq!(b["board"]["board_ms"], 12.0);
        assert!(b["board"].get("members").is_none());
        assert!(b.get("broken").is_none());
    }

    #[test]
    fn the_budget_report_has_a_line_per_metric_and_names_regressions_and_new_metrics() {
        let base = serde_json::json!({"a": {"a_ms": 10.0}, "b": {"b_ms": 10.0}});
        let b = check_budgets(
            &[
                timed("a", &[("a_ms", 12.0)], true),
                timed("b", &[("b_ms", 900.0)], true),
                timed("c", &[("c_ms", 5.0)], true),
            ],
            &base,
            3.0,
            50.0,
        );
        let text = format_budgets(&b);
        for needle in ["a_ms", "b_ms", "c_ms", "REGRESSION", "new", "1 regression"] {
            assert!(text.contains(needle), "{needle} missing:\n{text}");
        }
        assert!(format_budgets(&[]).contains("0 regressions"));
    }

    #[test]
    fn the_table_shows_the_timing_metrics_of_a_passing_scenario() {
        let out = vec![timed(
            "board",
            &[("board_ms", 12.4), ("members", 100.0)],
            true,
        )];
        let t = table(&out);
        assert!(t.contains("board_ms=12") && !t.contains("members="), "{t}");
    }
}

#[cfg(test)]
mod build_args_tests {
    use super::{build_args, plain_build_args, server_build_args};
    use std::path::Path;

    #[test]
    fn the_plain_build_is_default_features_in_the_workspace_target_run_only_when_the_binary_is_stale()
     {
        let dbg = plain_build_args("debug", Path::new("/t"));
        let has = |args: &[String], a: &str| args.iter().any(|x| x == a);
        let flags = ["test-clock", "--features", "--release"].map(|f| has(&dbg, f));
        assert_eq!(flags, [false; 3], "{dbg:?}");
        assert_eq!(dbg.last().map(String::as_str), Some("/t"));
        let rel = plain_build_args("release", Path::new("/t"));
        assert!(rel.contains(&"--release".to_string()), "{rel:?}");
    }

    /// A throwaway directory with a binary and some inputs whose times are set by hand.
    fn timed_files(
        tag: &str,
        bin_age: u64,
        inputs_age: &[u64],
    ) -> (std::path::PathBuf, Vec<std::path::PathBuf>) {
        let dir = crate::test_dir::TestDir::new(tag);
        std::fs::create_dir_all(&dir).unwrap();
        let now = std::time::SystemTime::now();
        let set = |p: &std::path::Path, age: u64| {
            std::fs::write(p, "x").unwrap();
            let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
            f.set_modified(now - std::time::Duration::from_secs(age))
                .unwrap();
        };
        let bin = dir.join("klatch");
        set(&bin, bin_age);
        let inputs: Vec<std::path::PathBuf> = inputs_age
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let p = dir.join(format!("in{i}.rs"));
                set(&p, *a);
                p
            })
            .collect();
        std::mem::forget(dir);
        (bin, inputs)
    }

    /// The workspace's binary is used as it stands when it exists and no input of it is newer; cargo is run otherwise
    /// (#1789: a cargo run here relinked the binary under the running tests).
    #[test]
    fn the_workspace_binary_is_fresh_only_when_it_exists_and_no_input_is_newer() {
        // inputs older than the binary: fresh
        let (bin, inputs) = timed_files("1789-fresh", 10, &[100, 50, 20]);
        assert!(super::workspace_binary_is_fresh(&bin, &inputs));
        // one input newer than the binary: stale
        let (bin, inputs) = timed_files("1789-stale", 10, &[100, 5, 20]);
        assert!(!super::workspace_binary_is_fresh(&bin, &inputs));
        // no binary: stale
        let (bin, inputs) = timed_files("1789-absent", 10, &[100]);
        std::fs::remove_file(&bin).unwrap();
        assert!(!super::workspace_binary_is_fresh(&bin, &inputs));
        // a missing input does not make it stale; no inputs at all is fresh
        let (bin, mut inputs) = timed_files("1789-missing", 10, &[100]);
        inputs.push(bin.with_file_name("nowhere.rs"));
        assert!(super::workspace_binary_is_fresh(&bin, &inputs));
        // the real inputs are found: klatch's sources, its manifest and the lock file
        let real = super::klatch_inputs();
        assert!(real.len() > 100, "{} inputs", real.len());
        assert!(
            real.iter().any(|p| p.ends_with("klatch/src/lib.rs")),
            "no lib.rs"
        );
        assert!(real.iter().any(|p| p.ends_with("Cargo.lock")));
    }

    /// The test-clock build is skipped when its binary is fresh: nextest runs one process per test, and each ran a cargo
    /// build under the exclusive lock, so the tests queued behind one another (a staircase in CI).
    #[test]
    fn a_fresh_binary_is_not_rebuilt_and_a_stale_or_absent_one_is() {
        let (bin, inputs) = timed_files("fresh-skip", 10, &[100, 50]);
        let mut ran = 0;
        super::build_unless_fresh(&bin, &inputs, || {
            ran += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(ran, 0, "a fresh binary must not be rebuilt");
        let (bin, inputs) = timed_files("fresh-stale", 10, &[100, 5]);
        super::build_unless_fresh(&bin, &inputs, || {
            ran += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(ran, 1, "a stale binary must be rebuilt");
        std::fs::remove_file(&bin).unwrap();
        let err = super::build_unless_fresh(&bin, &inputs, || Err("boom".into()));
        assert_eq!(err, Err("boom".to_string()), "a build error is passed on");
    }

    /// The plain binary must not be a test-clock build, whatever built it last.
    #[test]
    fn a_test_clock_binary_is_refused_as_the_plain_one() {
        let bin = Path::new("/w/target/debug/klatch");
        assert!(super::test_clock_complaint(bin, "klatch 0.2.0 (abc, test-clock)").is_some());
        assert!(super::test_clock_complaint(bin, "klatch 0.2.0 (abc)").is_none());
    }

    /// Getting the plain binary must not touch the workspace's own `target/debug/klatch` (#1789): the workspace test
    /// build leaves a feature-unified klatch there, other tests spawn it by `CARGO_BIN_EXE_klatch` while this runs, and a
    /// cargo build that relinks it makes their spawn fail with ENOENT. Deterministic: after a workspace build a `cargo
    /// build -p klatch` differs from it and relinks the file (the old plain build did exactly that), so the file's
    /// identity, time and size must be the same after.
    #[cfg(unix)]
    #[test]
    fn building_the_plain_binary_leaves_the_workspace_binary_alone() {
        use std::os::unix::fs::MetadataExt;
        let layout = super::BuildLayout::of_running_bench().unwrap();
        let ws = layout.profile.join(super::exe_name("klatch"));
        let Ok(before) = std::fs::metadata(&ws) else {
            eprintln!(
                "skipped: {} is not built (only this crate's tests were built)",
                ws.display()
            );
            return;
        };
        if !super::workspace_binary_is_fresh(&ws, &super::klatch_inputs()) {
            eprintln!(
                "skipped: {} is older than klatch's sources, so it is rebuilt by design",
                ws.display()
            );
            return;
        }
        let id = |m: &std::fs::Metadata| (m.ino(), m.mtime(), m.mtime_nsec(), m.len());
        let plain = super::build_plain_binary().expect("the plain klatch binary");
        let after = std::fs::metadata(&ws).expect("the workspace binary is still there");
        assert_eq!(
            id(&after),
            id(&before),
            "getting {} replaced {}: a test that spawns it meanwhile gets ENOENT (#1789)",
            plain.display(),
            ws.display()
        );
    }

    #[test]
    fn the_server_build_is_klatch_server_in_the_same_profile_and_its_own_target_dir() {
        let rel = server_build_args("release", Path::new("/t/bench-bin-server"));
        assert!(rel.contains(&"klatch-server".to_string()), "{rel:?}");
        assert!(rel.contains(&"--release".to_string()), "{rel:?}");
        assert!(
            !rel.contains(&"test-clock".to_string()),
            "the server is built as shipped: {rel:?}"
        );
        let dbg = server_build_args("debug", Path::new("/t/bench-bin-server"));
        assert!(!dbg.contains(&"--release".to_string()), "{dbg:?}");
        assert_eq!(dbg.last().map(String::as_str), Some("/t/bench-bin-server"));
    }

    #[test]
    fn a_release_bench_builds_the_release_binary() {
        let args = build_args("release", Path::new("/t/bench-bin"));
        assert!(args.contains(&"--release".to_string()), "{args:?}");
    }

    #[test]
    fn a_debug_bench_builds_the_debug_binary() {
        let args = build_args("debug", Path::new("/t/bench-bin"));
        assert!(!args.contains(&"--release".to_string()), "{args:?}");
        assert_eq!(args.last().map(String::as_str), Some("/t/bench-bin"));
    }
}

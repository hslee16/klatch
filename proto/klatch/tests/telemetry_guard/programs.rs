//! The programs the crate may start, by name and by file, and the check that reads every `Command` use from tokens.

use super::{listed_and_test_only, parent_text};
use crate::net_scan::{self, CommandUse};

/// Test-only modules that may run a program chosen at run time: they run the test binary again in a child process with
/// a private environment, or start a stand-in for the coding agent's process, so key, registry and home paths can be
/// tested without the real ones. Exact paths relative to the crate, never a suffix: a new file needs a new line here,
/// and must be declared `#[cfg(test)] mod name;` in its parent so it is never part of the shipped binary (#771).
pub const TEST_ONLY_SPAWNERS: &[&str] = &[
    "src/admin/command_tests.rs",
    "src/harness/linux_real.rs",
    "src/harness/ps_snapshot/tests/orphan_tests.rs",
    "src/keys/linux/survivor_tests.rs",
    "src/member/custody/survivor_tests.rs",
    "src/member/identity/survivor_tests.rs",
    "src/store/encrypt/restore_crash_tests.rs",
    "src/store/encrypt/restore_tests.rs",
];

/// Shipped modules that may run a program chosen at run time because they choose it from a fixed list of absolute paths
/// and never look a name up through PATH: the process table reader (#1568); the doctor's channel dry start (#2784), which runs only an absolute path to a file called klatch-server, from the klatch MCP entry, with `--check`; and the ensure-receivers hook (#1341), which
/// runs the one absolute path the operator gave `klatch init --ensure-receivers` and that it checks at every run to be a
/// file inside the repository or the klatch install directory after resolving links, never a name looked up through PATH,
/// never the forwarder, with its output discarded and a bounded run time. Exact path, never a suffix, and the file may
/// hold exactly one `Command::new(` (checked in `no_telemetry.rs`), so a second spawn needs a new line here.
pub const FIXED_PATH_SPAWNERS: &[&str] = &[
    "src/harness/ps_snapshot.rs",
    "src/ensure_receivers.rs",
    "src/doctor/channel_start.rs",
];

/// Whether the file at `rel` may run a program chosen at run time: it is listed in `exempt` by its exact path and
/// `parent_text` (the declaring file) declares it under `#[cfg(test)]`.
pub fn is_test_only_spawner(
    rel: &str,
    exempt: &[&str],
    parent_text: &dyn Fn(&str) -> Option<String>,
) -> bool {
    listed_and_test_only(rel, exempt, parent_text)
}

/// Where a program name may be started: the file, and whether the call has to be in test code. `WholeFile` is a file that
/// its parent declares under `#[cfg(test)]`; `InTestItem` is a `#[cfg(test)]` item inside a shipped file.
#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Shipped,
    InTestItem,
    WholeFile,
}

/// The programs klatch starts by literal name, and the only files that may start each (#1783: a name allowed in one file
/// is not allowed in all). git finds a repository (and the build script reads the commit); ps is the process table of a
/// unit test; secret-tool, busctl and dbus-send ask the keyring (the last two only whether a locked keyring hid a key, #561; dbus-send only where busctl is missing, #563); codex is only
/// `--version` and `queue --help` in `klatch doctor`; claude is `--version` and `mcp get klatch` in `klatch doctor`, and `mcp add` in `klatch init --channel` after a yes (#2784), and before `klatch wake`
/// (#482: no login, no model call) and, only when an operator opts in with `klatch judge run --hosted-judge`, one headless
/// call per queued item (#960): the one call that reaches a model service; sh runs only in unit tests (a script that must
/// become executable, a child that exits, a fifo). Every other program is run for a local answer and is not asked to talk
/// to a network. The Rust client starts the binary the caller names.
pub const PROGRAM_FILES: &[(&str, &str, Scope)] = &[
    ("git", "src/member/scope.rs", Scope::Shipped),
    ("git", "build.rs", Scope::Shipped),
    ("ps", "src/session/cancel_hook_tests.rs", Scope::WholeFile),
    ("secret-tool", "src/keys/linux.rs", Scope::Shipped),
    ("busctl", "src/keys/linux.rs", Scope::Shipped),
    ("dbus-send", "src/keys/linux.rs", Scope::Shipped),
    ("codex", "src/codex.rs", Scope::Shipped),
    ("claude", "src/gateway/claude_judge.rs", Scope::Shipped),
    ("claude", "src/harness/capability.rs", Scope::Shipped),
    ("claude", "src/init/channel.rs", Scope::Shipped),
    ("claude", "src/init/claude_version.rs", Scope::Shipped),
    ("sh", "src/harness/process.rs", Scope::InTestItem),
    ("sh", "src/keys/linux.rs", Scope::InTestItem),
    ("sh", "src/proof/filelimit.rs", Scope::InTestItem),
];

/// The programs the integration tests (`tests/`, test crates that run the built binary) may start by literal name.
pub const TEST_CRATE_PROGRAMS: &[&str] = &["bash", "sh", "ps", "kill", "secret-tool", "git"];

/// Whether the file at `rel` may start the program `p` by literal name, `in_test` saying whether the call is inside a
/// `#[cfg(test)]` item.
fn may_run(rel: &str, p: &str, in_test: bool) -> bool {
    may_run_with(rel, p, in_test, &parent_text)
}

/// `may_run` with the declaring file of `rel` read by `parent` (a planted parent in a test).
pub fn may_run_with(
    rel: &str,
    p: &str,
    in_test: bool,
    parent: &dyn Fn(&str) -> Option<String>,
) -> bool {
    let listed = PROGRAM_FILES.iter().any(|(prog, file, scope)| {
        *prog == p
            && *file == rel
            && match scope {
                Scope::Shipped => true,
                Scope::InTestItem => in_test,
                Scope::WholeFile => is_test_only_spawner(rel, &[file], parent),
            }
    });
    listed || (rel.starts_with("tests/") && TEST_CRATE_PROGRAMS.contains(&p))
}

/// Whether the file at `rel` may start a program chosen at run time: the client (`src/client.rs` by its exact path, so a
/// file of that name in `fuzz` or deeper in `src` may not, #1848), the fixed-path spawners, the listed test-only modules
/// and the integration tests.
fn may_run_any(rel: &str) -> bool {
    rel == "src/client.rs"
        || FIXED_PATH_SPAWNERS.contains(&rel)
        || is_test_only_spawner(rel, TEST_ONLY_SPAWNERS, &parent_text)
        || rel.starts_with("tests/")
}

/// Traits a test crate implements for `Command` to add a method that starts nothing: the file by exact path and the trait.
/// `Detach` (`tests/common/mod.rs`) puts the child in a session of its own with `pre_exec(setsid)` (#1233); it makes no
/// `Command` and names no program. A trait implemented for `Command` anywhere else is refused (#1790 4).
pub const COMMAND_TRAIT_IMPLS: &[(&str, &str)] = &[("tests/common/mod.rs", "Detach")];

/// Whether `what` (an `Indirect` use) is a listed trait impl for `Command` in `rel`.
fn indirect_allowed(rel: &str, what: &str) -> bool {
    COMMAND_TRAIT_IMPLS
        .iter()
        .any(|(file, tr)| *file == rel && what == format!("a trait {tr} implemented for Command"))
}

/// What is wrong with one way the file at `rel` starts a program, if anything.
fn command_problem(rel: &str, u: CommandUse) -> Option<String> {
    match u {
        CommandUse::Indirect { line, what } if !indirect_allowed(rel, &what) => {
            Some(format!("{rel}:{line}: {what}"))
        }
        CommandUse::Indirect { .. } => None,
        CommandUse::Call {
            line,
            program: Some(p),
            in_test,
        } => (!may_run(rel, &p, in_test)).then(|| format!("{rel}:{line}: runs {p}")),
        CommandUse::Call {
            line,
            program: None,
            ..
        } => {
            (!may_run_any(rel)).then(|| format!("{rel}:{line}: runs a program chosen at run time"))
        }
    }
}

/// What is wrong with the ways the source starts a program, if anything: a program not listed for this file, a program
/// chosen at run time outside the client and the test-only modules, or `Command::new` that is not called at once.
pub fn command_problems(rel: &str, text: &str) -> Vec<String> {
    net_scan::command_uses(text)
        .into_iter()
        .filter_map(|u| command_problem(rel, u))
        .collect()
}

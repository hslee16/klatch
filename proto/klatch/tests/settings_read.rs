//! Reading a Claude Code settings file is bounded (#2357): a FIFO, a device, or a file over 1 MiB never hangs or
//! fills memory in a failing command, `doctor` or `init`, and `init` writes nothing when it cannot read one. Links are
//! followed as before. Which program path the note may name is not decided here.
#![cfg(unix)]
mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const MIB: usize = 1024 * 1024;
const LIMIT: Duration = Duration::from_secs(20);

/// Run klatch in `s`'s project and home with a store of its own; panic (after killing it) if it does not finish.
fn bounded(s: &Setup, args: &[&str]) -> Output {
    let store = s.home().join("store");
    std::fs::create_dir_all(&store).unwrap();
    // not a database, so every command that opens the store fails
    std::fs::write(store.join("rooms.db"), b"not a database, just bytes").unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .current_dir(s.project())
        .env("HOME", s.home())
        .env("KLATCH_HOME", &store)
        .env("KLATCH_KEY_DIR", s.home().join("keys"))
        .env("KLATCH_NAME", "child")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id() as libc::pid_t;
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(child.wait_with_output()));
    match wait.recv_timeout(LIMIT) {
        Ok(o) => o.unwrap(),
        Err(_) => {
            // SAFETY: kill takes plain integers; the child has not been reaped, so the pid is still its own
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("klatch {args:?} did not finish within {LIMIT:?}");
        }
    }
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn parent_of(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
}

fn fifo(path: &Path) {
    use std::os::unix::ffi::OsStrExt;
    parent_of(path);
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: a NUL-terminated path and a mode
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
}

fn link(target: &Path, at: &Path) {
    parent_of(at);
    std::os::unix::fs::symlink(target, at).unwrap();
}

/// A settings text of exactly `len` bytes with one klatch hook running `program`.
fn settings_of(program: &Path, len: usize) -> String {
    let cmd = format!("{} --discover hook --event SessionStart", program.display());
    let mut json = serde_json::json!({
        "hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": cmd}]}]}
    })
    .to_string();
    assert!(json.len() <= len);
    json.push_str(&" ".repeat(len - json.len()));
    json
}

fn write(path: &Path, content: &str) {
    parent_of(path);
    std::fs::write(path, content).unwrap();
}

/// A file that stands for an installed binary: it only has to exist.
fn fake_installed(s: &Setup, dir: &str) -> PathBuf {
    let bin = s.home().join(dir).join("klatch");
    write(&bin, "");
    bin
}

fn names(o: &Output, program: &Path) -> bool {
    text(o).contains(&program.display().to_string())
}

#[test]
fn a_failing_command_finishes_when_the_project_settings_are_a_fifo_and_still_reads_the_user_file() {
    let s = Setup::new();
    let user_bin = fake_installed(&s, "user-bin");
    write(&s.user_settings(), &settings_of(&user_bin, 4096));
    fifo(&s.project_settings());
    let o = bounded(&s, &["read", "lobby"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("Error:"), "{}", text(&o));
    assert!(names(&o, &user_bin), "{}", text(&o));
}

#[test]
fn a_settings_file_over_the_cap_is_not_read_for_the_note_and_one_at_the_cap_is() {
    let s = Setup::new();
    let bin = fake_installed(&s, "bin");
    write(&s.project_settings(), &settings_of(&bin, MIB));
    let at = bounded(&s, &["read", "lobby"]);
    assert!(names(&at, &bin), "{}", text(&at));
    write(&s.project_settings(), &settings_of(&bin, MIB + 1));
    let over = bounded(&s, &["read", "lobby"]);
    assert!(!over.status.success());
    assert!(!names(&over, &bin), "{}", text(&over));
}

#[test]
fn doctor_says_why_it_could_not_read_a_fifo_a_device_or_an_oversized_file() {
    let s = Setup::new();
    let bin = fake_installed(&s, "bin");
    fifo(&s.project_settings());
    link(Path::new("/dev/null"), &s.user_settings());
    let t = text(&bounded(&s, &["doctor"]));
    for label in ["project", "user"] {
        let line = format!("hooks ({label}): ");
        let found = t
            .lines()
            .any(|l| l.contains(&line) && l.contains("not a regular file"));
        assert!(found, "{label}: {t}");
    }
    std::fs::remove_file(s.project_settings()).unwrap();
    write(&s.project_settings(), &settings_of(&bin, MIB + 1));
    let t = text(&bounded(&s, &["doctor"]));
    assert!(t.contains("larger than 1 MiB"), "{t}");
}

/// `init`, `init --uninstall` and a consent change over both scopes, with the project file bad and the user file good:
/// each fails, says why, and leaves both files as they were.
fn init_writes_nothing(s: &Setup, why: &str) {
    let bin = fake_installed(s, "bin");
    let user = settings_of(&bin, 4096);
    write(&s.user_settings(), &user);
    let before = std::fs::symlink_metadata(s.project_settings()).unwrap();
    for args in [
        &["init", "--scope", "both", "--yes"][..],
        &["init", "--scope", "both", "--yes", "--uninstall"][..],
        &["consent", "join", "off", "--scope", "both", "--yes"][..],
    ] {
        let o = bounded(s, args);
        assert!(!o.status.success(), "{args:?}: {}", text(&o));
        assert!(text(&o).contains(why), "{args:?}: {}", text(&o));
        assert_eq!(std::fs::read_to_string(s.user_settings()).unwrap(), user);
        let after = std::fs::symlink_metadata(s.project_settings()).unwrap();
        assert_eq!(after.file_type(), before.file_type(), "{args:?}");
        assert_eq!(after.len(), before.len(), "{args:?}");
    }
}

#[test]
fn init_writes_nothing_when_a_settings_file_is_a_fifo() {
    let s = Setup::new();
    fifo(&s.project_settings());
    init_writes_nothing(&s, "not a regular file");
}

#[test]
fn init_writes_nothing_when_a_settings_file_is_over_the_cap() {
    let s = Setup::new();
    write(
        &s.project_settings(),
        &settings_of(Path::new("/x/klatch"), MIB + 1),
    );
    init_writes_nothing(&s, "larger than 1 MiB");
}

#[test]
fn dev_zero_is_refused_without_being_read() {
    let s = Setup::new();
    link(Path::new("/dev/zero"), &s.project_settings());
    let o = bounded(&s, &["read", "lobby"]);
    assert!(text(&o).contains("Error:"), "{}", text(&o));
    let t = text(&bounded(&s, &["doctor"]));
    assert!(t.contains("not a regular file"), "{t}");
    init_writes_nothing(&s, "not a regular file");
}

#[test]
fn a_codex_hooks_file_that_is_a_fifo_stops_init_without_a_write() {
    let s = Setup::new();
    let hooks = s.home().join(".codex/hooks.json");
    fifo(&hooks);
    for args in [
        &["init", "--codex", "--yes"][..],
        &["init", "--codex", "--yes", "--uninstall"][..],
    ] {
        let o = bounded(&s, args);
        assert!(!o.status.success(), "{args:?}: {}", text(&o));
        assert!(
            text(&o).contains("not a regular file"),
            "{args:?}: {}",
            text(&o)
        );
        assert!(!std::fs::symlink_metadata(&hooks).unwrap().is_file());
    }
}

#[test]
fn links_that_leave_the_project_are_followed_as_before() {
    // a linked `.claude` directory (a worktree or a dotfile manager) and a linked settings file
    for link_the_directory in [true, false] {
        let s = Setup::new();
        let bin = fake_installed(&s, "bin");
        let shared = s.home().join("shared");
        write(
            &shared.join("settings.local.json"),
            &settings_of(&bin, 4096),
        );
        if link_the_directory {
            link(&shared, &s.project().join(".claude"));
        } else {
            link(&shared.join("settings.local.json"), &s.project_settings());
        }
        let o = bounded(&s, &["read", "lobby"]);
        assert!(names(&o, &bin), "{link_the_directory}: {}", text(&o));
        let t = text(&bounded(&s, &["doctor"]));
        assert!(t.contains("hooks (project): "), "{t}");
        assert!(!t.contains("could not be read"), "{t}");
        let o = bounded(&s, &["init", "--scope", "project", "--yes"]);
        assert!(o.status.success(), "{link_the_directory}: {}", text(&o));
    }
}

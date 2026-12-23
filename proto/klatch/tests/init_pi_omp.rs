//! `klatch init --harness pi|omp` (#3081): installs the Pi and omp extension in the user scope or at an explicit path, never
//! in a project (omp loads project extensions with no trust prompt). Every test runs the real binary with a throwaway home;
//! the real ~/.pi and ~/.omp are never read or written.
mod common;

use common::*;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

/// The extension the binary carries: the one file of the crate, which the tests also load.
const EXTENSION: &str = include_str!("../assets/pi-omp/klatch.ts");

struct Ext {
    setup: Setup,
}

impl Ext {
    fn new() -> Self {
        Ext {
            setup: Setup::new(),
        }
    }
    fn user_file(&self, harness: &str) -> PathBuf {
        self.setup
            .home()
            .join(format!(".{harness}"))
            .join("agent")
            .join("extensions")
            .join("klatch.ts")
    }
    fn dir(&self) -> PathBuf {
        self.setup.home().join("chosen-dir")
    }
    fn init(&self, harness: &str, args: &[&str], stdin: &str) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_klatch"));
        cmd.env_remove("KLATCH_IDENTITY_FILE")
            .env_clear()
            .current_dir(self.setup.project())
            .env("HOME", self.setup.home())
            .args(["init", "--harness", harness])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

fn out(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn the_user_scope_installs_the_extension_for_each_harness() {
    for harness in ["pi", "omp"] {
        let e = Ext::new();
        let o = e.init(harness, &["--scope", "user", "--yes"], "");
        assert!(o.status.success(), "{}", out(&o));
        assert_eq!(
            std::fs::read_to_string(e.user_file(harness)).unwrap(),
            EXTENSION,
            "{harness}"
        );
        let text = out(&o);
        assert!(text.contains("Tested on"), "the pinned versions: {text}");
        assert!(
            text.contains("not verified"),
            "stays unverified until run live: {text}"
        );
        assert!(text.contains("#3194"), "enforcement arrives later: {text}");
        let copies: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("model provider"))
            .collect();
        assert_eq!(copies.len(), 1, "where the text goes (#3087): {text}");
        for part in ["plaintext", "session file", "sealed rooms", "SECURITY.md"] {
            assert!(copies[0].contains(part), "{part}: {text}");
        }
    }
}

#[test]
fn an_explicit_directory_installs_there_and_says_how_to_load_it() {
    let e = Ext::new();
    let dir = e.dir();
    let o = e.init(
        "omp",
        &["--extension-dir", dir.to_str().unwrap(), "--yes"],
        "",
    );
    assert!(o.status.success(), "{}", out(&o));
    let file = dir.join("klatch.ts");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), EXTENSION);
    assert!(
        out(&o).contains(&format!("-e {}", file.display())),
        "{}",
        out(&o)
    );
    assert!(!e.user_file("omp").exists(), "nothing in the user scope");
}

#[test]
fn a_run_that_asks_nothing_must_say_where() {
    let e = Ext::new();
    let o = e.init("pi", &["--yes"], "");
    assert!(!o.status.success());
    assert!(out(&o).contains("--scope user"), "{}", out(&o));
    assert!(out(&o).contains("--extension-dir"), "{}", out(&o));
    assert!(!e.user_file("pi").exists());
}

#[test]
fn a_project_is_never_a_place_to_install() {
    for scope in ["project", "both"] {
        let e = Ext::new();
        let o = e.init("omp", &["--scope", scope, "--yes"], "");
        assert!(!o.status.success(), "{scope}");
        assert!(out(&o).contains("never in a project"), "{}", out(&o));
        assert!(!e.setup.project().join(".omp").exists());
        assert!(!e.user_file("omp").exists());
    }
}

#[test]
fn a_second_run_changes_nothing_and_says_so() {
    let e = Ext::new();
    e.init("pi", &["--scope", "user", "--yes"], "");
    let file = e.user_file("pi");
    let before = std::fs::metadata(&file).unwrap().modified().unwrap();
    let o = e.init("pi", &["--scope", "user", "--yes"], "");
    assert!(o.status.success(), "{}", out(&o));
    assert!(out(&o).contains("already installed"), "{}", out(&o));
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        before
    );
}

#[test]
fn an_older_klatch_copy_is_replaced_and_a_foreign_file_is_not() {
    let e = Ext::new();
    let file = e.user_file("omp");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "// klatch extension for Pi and omp, part 1 (#3077): old\n",
    )
    .unwrap();
    let o = e.init("omp", &["--scope", "user", "--yes"], "");
    assert!(o.status.success(), "{}", out(&o));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), EXTENSION);

    let f = Ext::new();
    let foreign = f.user_file("omp");
    std::fs::create_dir_all(foreign.parent().unwrap()).unwrap();
    std::fs::write(&foreign, "export default () => {}\n").unwrap();
    let o = f.init("omp", &["--scope", "user", "--yes"], "");
    assert!(!o.status.success(), "{}", out(&o));
    assert!(out(&o).contains("not written by klatch"), "{}", out(&o));
    assert_eq!(
        std::fs::read_to_string(&foreign).unwrap(),
        "export default () => {}\n"
    );
}

#[test]
fn uninstall_removes_klatchs_file_and_nothing_else() {
    let e = Ext::new();
    e.init("pi", &["--scope", "user", "--yes"], "");
    let file = e.user_file("pi");
    let other = file.parent().unwrap().join("other.ts");
    std::fs::write(&other, "x").unwrap();
    let o = e.init("pi", &["--scope", "user", "--uninstall", "--yes"], "");
    assert!(o.status.success(), "{}", out(&o));
    assert!(!file.exists());
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "x");
    // a foreign file is left alone
    std::fs::write(&file, "export default () => {}\n").unwrap();
    let o = e.init("pi", &["--scope", "user", "--uninstall", "--yes"], "");
    assert!(file.exists(), "{}", out(&o));
}

#[test]
fn a_question_is_asked_when_nothing_was_said_and_a_no_writes_nothing() {
    let e = Ext::new();
    let o = e.init("omp", &[], "user\nn\n");
    assert!(o.status.success(), "{}", out(&o));
    assert!(
        out(&o).contains("user scope or an explicit path"),
        "{}",
        out(&o)
    );
    assert!(!e.user_file("omp").exists());
    let o = e.init("omp", &[], "user\ny\n");
    assert!(o.status.success(), "{}", out(&o));
    assert!(e.user_file("omp").exists());
}

#[test]
fn options_for_claude_codes_settings_are_refused() {
    let e = Ext::new();
    let o = e.init("omp", &["--scope", "user", "--yes", "--wake"], "");
    assert!(!o.status.success());
    assert!(out(&o).contains("--wake"), "{}", out(&o));
    assert!(!e.user_file("omp").exists());
}

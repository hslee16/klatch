//! #2387: a settings file that changes while a prompt is open is not overwritten. Each test drives the real function
//! with an input that edits the file the moment the answer is read, which is when a live session would.

use super::*;
use crate::test_dir::TestDir;
use std::io::{BufRead, Cursor, Read};

/// An input that rewrites a file the first time it is read, then answers from `answers`.
struct EditsOnRead {
    answers: Cursor<Vec<u8>>,
    path: PathBuf,
    text: Option<String>,
    /// The number of answer bytes already read when the file is edited (that is, just before the last answer).
    edit_at: u64,
}

impl EditsOnRead {
    fn new(answers: &str, path: &Path, text: Option<&str>) -> Self {
        let edit_at =
            answers.len() as u64 - answers.trim_end().rsplit('\n').next().unwrap().len() as u64 - 1;
        Self {
            answers: Cursor::new(answers.as_bytes().to_vec()),
            path: path.to_path_buf(),
            text: text.map(String::from),
            edit_at,
        }
    }
    fn edit(&mut self) {
        if self.answers.position() < self.edit_at {
            return;
        }
        if let Some(text) = self.text.take() {
            std::fs::write(&self.path, text).unwrap();
        }
    }
}

impl Read for EditsOnRead {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.edit();
        self.answers.read(buf)
    }
}

impl BufRead for EditsOnRead {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.edit();
        self.answers.fill_buf()
    }
    fn consume(&mut self, amt: usize) {
        self.answers.consume(amt);
    }
}

const CHANGED: &str = r#"{"permissions":{"allow":["Bash(ls)"]}}"#;

fn options(uninstall: bool) -> Options {
    Options {
        scope: Some(Scope::Project),
        board: None,
        yes: false,
        no_lobby: false,
        no_session_end: false,
        enforce: flags::Switch::Keep,
        wake: flags::Switch::Keep,
        wake_inbox: flags::Switch::Keep,
        checkpoint: flags::Switch::Keep,
        passive_claims: flags::Switch::Keep,
        machine_status: flags::Switch::Keep,
        stop_warn: flags::Switch::Keep,
        stop_mail: flags::Switch::Keep,
        reply_note: flags::Switch::Keep,
        pre_edit_warn: flags::Switch::Keep,
        pre_edit_claims: flags::Switch::Keep,
        ensure_receivers: Ensure::Keep,
        uninstall,
        force: false,
        codex: false,
        harness: None,
        extension_dir: None,
        channel: None,
    }
}

fn settings(project: &Path) -> PathBuf {
    project.join(".claude").join("settings.local.json")
}

fn run_with(
    opts: &Options,
    project: &Path,
    input: &mut EditsOnRead,
) -> (String, anyhow::Result<()>) {
    let mut out = Vec::new();
    let places = Places {
        project_dir: project,
        home: None,
        bin: Path::new("/opt/klatch/klatch"),
        codex_home: None,
    };
    let r = run(
        opts,
        &mut Io {
            input,
            out: &mut out,
            fancy: false,
        },
        &places,
    );
    (String::from_utf8(out).unwrap(), r)
}

fn project_with(name: &str, text: &str) -> (TestDir, PathBuf) {
    let d = TestDir::new(name);
    let f = settings(&d);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, text).unwrap();
    (d, f)
}

#[test]
fn init_refuses_when_the_file_changed_while_the_prompt_was_open() {
    let (d, f) = project_with("recheck-init", r#"{"model":"x"}"#);
    let mut input = EditsOnRead::new("\n\n\ny\n", &f, Some(CHANGED));
    let (out, r) = run_with(&options(false), &d, &mut input);
    let err = format!("{:#}", r.unwrap_err());
    assert!(err.contains("changed while"), "{err}");
    assert!(err.contains("Run the command again"), "{err}");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), CHANGED);
    assert!(!out.contains("wrote "), "{out}");
}

#[test]
fn init_still_writes_when_the_file_did_not_change() {
    let (d, f) = project_with("recheck-same", r#"{"model":"x"}"#);
    let mut input = EditsOnRead::new("\n\n\ny\n", &f, None);
    let (out, r) = run_with(&options(false), &d, &mut input);
    r.unwrap();
    assert!(out.contains("wrote "), "{out}");
    assert!(std::fs::read_to_string(&f).unwrap().contains("hook"));
}

#[test]
fn init_refuses_when_the_file_appeared_while_the_prompt_was_open() {
    let d = TestDir::new("recheck-appeared");
    let f = settings(&d);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let mut input = EditsOnRead::new("\n\n\ny\n", &f, Some(CHANGED));
    let (_, r) = run_with(&options(false), &d, &mut input);
    assert!(r.is_err());
    assert_eq!(std::fs::read_to_string(&f).unwrap(), CHANGED);
}

#[test]
fn uninstall_refuses_when_the_file_changed_while_the_prompt_was_open() {
    let (d, f) = project_with("recheck-uninstall", "{}");
    let installed = {
        let v = merge_hooks(None, "/opt/klatch/klatch", None, true).unwrap();
        serde_json::to_string_pretty(&v).unwrap()
    };
    std::fs::write(&f, &installed).unwrap();
    let mut input = EditsOnRead::new("y\n", &f, Some(CHANGED));
    let (_, r) = run_with(&options(true), &d, &mut input);
    let err = format!("{:#}", r.unwrap_err());
    assert!(err.contains("changed while"), "{err}");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), CHANGED);
}

#[test]
fn uninstall_does_not_delete_a_file_that_changed_while_the_prompt_was_open() {
    let (d, f) = project_with("recheck-delete", "{}");
    let v = merge_hooks(None, "/opt/klatch/klatch", None, true).unwrap();
    std::fs::write(&f, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    let mut input = EditsOnRead::new("y\n", &f, Some(CHANGED));
    let (_, r) = run_with(&options(true), &d, &mut input);
    assert!(r.is_err());
    assert!(f.exists());
    assert_eq!(std::fs::read_to_string(&f).unwrap(), CHANGED);
}

//! #1805: `init` names a settings file, a home or a data directory taken from a flag, an environment variable or the
//! project in the lines it prints and in its errors; each is escaped. Every test drives the real function with a path
//! holding an escape sequence, a bidi override and a zero width character.

use super::*;
use crate::path_echo_fixture::{ESCAPED, NASTY, Scratch, clean, err, nasty_gone};
use std::io::Cursor;

fn options(yes: bool) -> Options {
    Options {
        scope: Some(Scope::Project),
        board: None,
        yes,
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
        uninstall: false,
        force: false,
        codex: false,
        harness: None,
        extension_dir: None,
        channel: None,
    }
}

/// Run `init` on a project directory and a home; the output and the result.
fn run_in(
    opts: &Options,
    project: &Path,
    home: Option<&Path>,
    answers: &str,
) -> (String, anyhow::Result<()>) {
    let mut input = Cursor::new(answers.as_bytes().to_vec());
    let mut out = Vec::new();
    let bin = Path::new("/opt/klatch/klatch");
    let places = Places {
        project_dir: project,
        home,
        bin,
        codex_home: home,
    };
    let r = run(
        opts,
        &mut Io {
            input: &mut input,
            out: &mut out,
            fancy: false,
        },
        &places,
    );
    (String::from_utf8(out).unwrap(), r)
}

fn settings_file(project: &Path) -> PathBuf {
    project.join(".claude").join("settings.local.json")
}

fn write_settings_text(project: &Path, text: &str) {
    let file = settings_file(project);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

#[test]
fn writing_a_settings_file_names_it_escaped() {
    let s = Scratch::new("init-write");
    let project = s.nasty();
    let (out, r) = run_in(&options(true), &project, None, "");
    r.unwrap();
    clean(&out);
    // the second run finds it in place
    let (out, r) = run_in(&options(true), &project, None, "");
    r.unwrap();
    assert!(out.contains("already up to date"), "{out}");
    clean(&out);
}

#[test]
fn declining_a_write_names_the_file_escaped_in_the_question_and_the_skip() {
    let s = Scratch::new("init-skip");
    let project = s.nasty();
    let (out, r) = run_in(&options(false), &project, None, "n\nn\nn\nn\n");
    r.unwrap();
    assert!(out.contains("skipped"), "{out}");
    clean(&out);
    assert!(!out.contains("wrote"), "{out}");
}

#[test]
fn a_settings_file_that_is_not_json_or_cannot_be_read_is_named_escaped() {
    let s = Scratch::new("init-read");
    let project = s.nasty();
    write_settings_text(&project, "{ not json");
    clean(&err(read_settings(&settings_file(&project))));
    // a directory where the file should be: it exists, and reading it fails
    let other = Scratch::new("init-read-dir");
    let p = other.nasty();
    std::fs::create_dir_all(settings_file(&p)).unwrap();
    clean(&err(read_settings(&settings_file(&p))));
    let (_, r) = run_in(&options(true), &p, None, "");
    clean(&err(r));
}

#[test]
fn a_settings_file_of_the_wrong_shape_is_refused_naming_it_escaped() {
    let s = Scratch::new("init-shape");
    let project = s.nasty();
    write_settings_text(&project, r#"{"hooks": "wrong"}"#);
    let (_, r) = run_in(&options(true), &project, None, "");
    clean(&err(r));
    let mut un = options(true);
    un.uninstall = true;
    let (_, r) = run_in(&un, &project, None, "");
    clean(&err(r));
}

#[test]
fn uninstalling_names_each_file_escaped() {
    let s = Scratch::new("init-un");
    let project = s.nasty();
    let mut un = options(true);
    un.uninstall = true;
    // nothing installed
    let (out, r) = run_in(&un, &project, None, "");
    r.unwrap();
    assert!(out.contains("nothing to remove"), "{out}");
    clean(&out);
    // installed: the diff header, the question and the skip, then the removal
    run_in(&options(true), &project, None, "").1.unwrap();
    let (out, r) = run_in(&options(false).with_uninstall(), &project, None, "n\n");
    r.unwrap();
    assert!(out.contains("Remove klatch's hooks from"), "{out}");
    assert!(out.contains("skipped"), "{out}");
    clean(&out);
    let (out, r) = run_in(&un, &project, None, "");
    r.unwrap();
    // init made the file and only klatch's hooks were in it, so uninstall deletes it (#2147)
    assert!(out.contains("deleted"), "{out}");
    clean(&out);
}

impl Options {
    fn with_uninstall(mut self) -> Options {
        self.uninstall = true;
        self
    }
}

#[test]
fn the_data_location_line_escapes_klatch_home_and_the_home_directory() {
    let from_env = next_steps(Some(std::ffi::OsStr::new(NASTY)), None);
    clean(&from_env);
    let from_home = next_steps(None, Some(&nasty_gone().parent().unwrap().join(NASTY)));
    clean(&from_home);
    assert!(from_home.contains("/.klatch"), "{from_home}");
}

#[test]
fn init_for_codex_names_hooks_json_escaped_when_it_writes_and_when_it_refuses() {
    let s = Scratch::new("init-codex");
    let home = s.nasty();
    let mut codex = options(true);
    codex.codex = true;
    codex.scope = None;
    let (out, r) = run_in(&codex, &home, Some(&home), "");
    r.unwrap();
    clean(&out);
    // the same file in the wrong shape
    std::fs::write(home.join("hooks.json"), r#"{"hooks": "wrong"}"#).unwrap();
    let (_, r) = run_in(&codex, &home, Some(&home), "");
    clean(&err(r));
}

#[test]
fn the_note_about_another_installed_binary_names_both_paths_escaped() {
    let s = Scratch::new("init-other");
    // the installed binary must be outside the project (#2357), so the hostile directory holds it, not the project
    let project = s.0.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let installed = s.nasty().join("klatch");
    std::fs::write(&installed, "").unwrap();
    let cmd = format!(
        "'{}' --discover hook --event PostToolUse",
        installed.display()
    );
    let settings = serde_json::json!({"hooks": {"PostToolUse": [{"hooks": [{"type": "command", "command": cmd}]}]}});
    write_settings_text(&project, &settings.to_string());
    let note = other_binary_note(&nasty_gone(), &project, None).expect("a note");
    clean(&note);
    assert_eq!(note.matches(ESCAPED).count(), 3, "{note}");
}

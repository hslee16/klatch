//! The scope question of `init` (#1416): it recommends the user scope without making it the default, says in plain
//! words what a user-scope entry reaches before showing the diff, and notes a klatch entry already in the other scope.
//! Throwaway directories only; no real Claude Code settings are read or written.

use super::*;
use crate::test_dir::TestDir;
use std::io::Cursor;

const BIN: &str = "/opt/klatch/klatch";

fn opts(scope: Option<Scope>, yes: bool) -> Options {
    Options {
        scope,
        board: None,
        yes,
        no_lobby: false,
        no_session_end: false,
        enforce: Switch::Keep,
        wake: Switch::Keep,
        wake_inbox: Switch::Keep,
        checkpoint: Switch::Keep,
        passive_claims: Switch::Keep,
        machine_status: Switch::Keep,
        stop_warn: Switch::Keep,
        stop_mail: Switch::Keep,
        reply_note: Switch::Keep,
        pre_edit_warn: Switch::Keep,
        pre_edit_claims: Switch::Keep,
        ensure_receivers: Ensure::Keep,
        uninstall: false,
        force: false,
        codex: false,
        harness: None,
        extension_dir: None,
        channel: None,
    }
}

fn go(o: &Options, project: &Path, home: &Path, answers: &str) -> (String, anyhow::Result<()>) {
    let mut input = Cursor::new(answers.as_bytes().to_vec());
    let mut out = Vec::new();
    let places = Places {
        project_dir: project,
        home: Some(home),
        bin: Path::new(BIN),
        codex_home: None,
    };
    let r = run(
        o,
        &mut Io {
            input: &mut input,
            out: &mut out,
            fancy: false,
        },
        &places,
    );
    (String::from_utf8(out).unwrap(), r)
}

fn dirs(name: &str) -> (TestDir, PathBuf, PathBuf) {
    let d = TestDir::new(name);
    let project = d.join("project");
    let home = d.join("home");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    (d, project, home)
}

const WORDS: &str = "every Claude Code session you start, in any directory, will run klatch hooks";

#[test]
fn the_scope_question_recommends_user_scope_and_keeps_project_the_default() {
    let (_d, project, home) = dirs("scope-q");
    // an empty answer to every question: the default scope is still project, and nothing is written for user
    let (out, r) = go(&opts(None, false), &project, &home, "\n\n\n\n\n\n");
    r.unwrap();
    let question = out.lines().next().unwrap();
    assert!(question.contains("[project]"), "{question}");
    assert!(
        question.contains("recommended"),
        "the question names the recommendation: {question}"
    );
    assert!(
        question.contains("worktree"),
        "it says why (worktrees, other projects): {question}"
    );
    assert!(!home.join(".claude/settings.json").exists());
    assert!(
        !out.contains(WORDS),
        "no warning when the scope is project: {out}"
    );
}

#[test]
fn a_user_scope_run_says_what_it_reaches_before_the_diff() {
    let (_d, project, home) = dirs("scope-words");
    let (out, r) = go(&opts(Some(Scope::User), true), &project, &home, "");
    r.unwrap();
    let at = out.find(WORDS).unwrap_or_else(|| panic!("{out}"));
    let diff = out.find("settings.json (user):").unwrap();
    assert!(at < diff, "the plain words come before the diff: {out}");
    assert!(
        out.contains("klatch init --uninstall"),
        "it says how to undo: {out}"
    );
}

#[test]
fn the_words_show_for_both_and_never_for_project() {
    let (_d, project, home) = dirs("scope-both");
    let (out, r) = go(&opts(Some(Scope::Both), true), &project, &home, "");
    r.unwrap();
    assert!(out.contains(WORDS), "{out}");
    let (_d2, project2, home2) = dirs("scope-proj");
    let (out2, r2) = go(&opts(Some(Scope::Project), true), &project2, &home2, "");
    r2.unwrap();
    assert!(!out2.contains(WORDS), "{out2}");
}

#[test]
fn a_project_run_notes_klatch_hooks_already_in_the_user_file() {
    let (_d, project, home) = dirs("scope-overlap");
    let (_, r) = go(&opts(Some(Scope::User), true), &project, &home, "");
    r.unwrap();
    let (out, r) = go(&opts(Some(Scope::Project), true), &project, &home, "");
    r.unwrap();
    assert!(
        out.contains("already has klatch hooks (user)"),
        "the project run names the user file: {out}"
    );
    assert!(out.contains("run twice"), "it says what that costs: {out}");
}

#[test]
fn a_user_run_notes_klatch_hooks_already_in_the_project_file() {
    let (_d, project, home) = dirs("scope-overlap2");
    let (_, r) = go(&opts(Some(Scope::Project), true), &project, &home, "");
    r.unwrap();
    let (out, r) = go(&opts(Some(Scope::User), true), &project, &home, "");
    r.unwrap();
    assert!(out.contains("already has klatch hooks (project)"), "{out}");
}

#[test]
fn no_note_when_the_other_scope_has_no_klatch_hooks_or_is_written_too() {
    let (_d, project, home) = dirs("scope-nonote");
    let (out, r) = go(&opts(Some(Scope::Project), true), &project, &home, "");
    r.unwrap();
    assert!(!out.contains("already has klatch hooks"), "{out}");
    let (_d2, p2, h2) = dirs("scope-nonote2");
    let (out2, r2) = go(&opts(Some(Scope::Both), true), &p2, &h2, "");
    r2.unwrap();
    assert!(!out2.contains("already has klatch hooks"), "{out2}");
}

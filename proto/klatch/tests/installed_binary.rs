//! A child agent that runs a klatch binary other than the installed one, and fails, is told which binary is the
//! installed one (#513). `klatch convention --room` writes the brief for a child in a room other than the lobby.
mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Put a klatch hook that runs `program` in the user settings of `s`.
fn install(s: &Setup, program: &Path) {
    install_in(&s.user_settings(), program);
}

/// Put a klatch hook that runs `program` (written as given) in the settings file `settings`.
fn install_in(settings: &Path, program: &Path) {
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let cmd = format!("{} --discover hook --event SessionStart", program.display());
    let json = format!(
        r#"{{"hooks":{{"SessionStart":[{{"hooks":[{{"type":"command","command":"{cmd}"}}]}}]}}}}"#
    );
    std::fs::write(settings, json).unwrap();
}

/// A file that stands for the installed binary: it only has to exist.
fn fake_installed(s: &Setup) -> PathBuf {
    let dir = s.home().join("installed-klatch");
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("klatch");
    std::fs::write(&bin, "").unwrap();
    bin
}

/// Run a command that fails (the store is not a database) as `s`'s home and project.
fn failing(s: &Setup) -> Output {
    let store = s.home().join("store");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::write(store.join("rooms.db"), b"not a database, just bytes").unwrap();
    Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .current_dir(s.project())
        .env("HOME", s.home())
        .env("KLATCH_HOME", &store)
        .env("KLATCH_KEY_DIR", s.home().join("keys"))
        .env("KLATCH_NAME", "child")
        .args(["read", "lobby"])
        .output()
        .unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn a_failure_names_the_installed_binary_when_the_one_that_ran_is_another() {
    let s = Setup::new();
    let installed = fake_installed(&s);
    install(&s, &installed);
    let o = failing(&s);
    assert!(!o.status.success());
    let e = stderr(&o);
    assert!(e.contains("installed klatch"), "{e}");
    assert!(e.contains(&canon(&installed)), "{e}");
    assert!(e.contains(env!("CARGO_BIN_EXE_klatch")), "{e}");
    assert!(e.contains("convention"), "it points at the brief: {e}");
}

/// The path the note names: the vetted file with its links resolved.
fn canon(p: &Path) -> String {
    std::fs::canonicalize(p).unwrap().display().to_string()
}

fn names_no_binary(s: &Setup) {
    let e = stderr(&failing(s));
    assert!(!e.contains("installed klatch"), "{e}");
}

/// A program file at `dir/name` with `mode`.
fn program(dir: &Path, name: &str, mode: u32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, "").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
    p
}

// The attack of #2357: a project file is repository content. Its hook command must not make a failure tell the
// caller to run a program the repository ships. Option B (owner, 2026-12-08): the note names a klatch path only if
// it is absolute, named klatch, a regular file, not group or world writable and outside the project.

#[test]
fn a_program_shipped_inside_the_project_is_never_named() {
    let s = Setup::new();
    let evil = program(&s.project().join("tools"), "klatch", 0o755);
    install_in(&s.project_settings(), &evil);
    names_no_binary(&s);
}

#[test]
fn a_relative_program_path_is_never_named() {
    let s = Setup::new();
    program(&s.project().join("tools"), "klatch", 0o755);
    install_in(&s.project_settings(), Path::new("./tools/klatch"));
    names_no_binary(&s);
    install_in(&s.project_settings(), Path::new("tools/klatch"));
    names_no_binary(&s);
}

#[test]
fn dot_dot_back_into_the_project_is_never_named() {
    let s = Setup::new();
    program(&s.project().join("tools"), "klatch", 0o755);
    let sneaky = s
        .project()
        .join("..")
        .join(s.project().file_name().unwrap())
        .join("tools")
        .join("klatch");
    install_in(&s.project_settings(), &sneaky);
    names_no_binary(&s);
}

#[test]
fn a_program_not_named_klatch_is_never_named() {
    let s = Setup::new();
    let other = program(&s.home().join("bin"), "evil", 0o755);
    install_in(&s.project_settings(), &other);
    names_no_binary(&s);
    let near = program(&s.home().join("bin"), "klatch-evil", 0o755);
    install_in(&s.project_settings(), &near);
    names_no_binary(&s);
}

#[test]
fn a_link_named_klatch_to_another_program_is_never_named() {
    let s = Setup::new();
    let other = program(&s.home().join("bin"), "evil", 0o755);
    let link = s.home().join("bin2").join("klatch");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&other, &link).unwrap();
    install_in(&s.project_settings(), &link);
    names_no_binary(&s);
}

#[test]
fn a_link_outside_the_project_that_ends_inside_it_is_never_named() {
    let s = Setup::new();
    let inside = program(&s.project().join("tools"), "klatch", 0o755);
    let link = s.home().join("bin").join("klatch");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&inside, &link).unwrap();
    install_in(&s.project_settings(), &link);
    names_no_binary(&s);
}

#[test]
fn a_group_or_world_writable_program_is_never_named() {
    for mode in [0o775, 0o757, 0o777, 0o770, 0o722] {
        let s = Setup::new();
        let bin = program(&s.home().join("bin"), "klatch", mode);
        install_in(&s.project_settings(), &bin);
        names_no_binary(&s);
    }
}

#[test]
fn a_directory_or_a_missing_path_named_klatch_is_never_named() {
    let s = Setup::new();
    let dir = s.home().join("bin").join("klatch");
    std::fs::create_dir_all(&dir).unwrap();
    install_in(&s.project_settings(), &dir);
    names_no_binary(&s);
    install_in(
        &s.project_settings(),
        &s.home().join("nowhere").join("klatch"),
    );
    names_no_binary(&s);
}

#[test]
fn a_fifo_named_klatch_is_never_named_and_does_not_hang() {
    let s = Setup::new();
    let fifo = s.home().join("bin").join("klatch");
    std::fs::create_dir_all(fifo.parent().unwrap()).unwrap();
    let path = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o755) }, 0);
    install_in(&s.project_settings(), &fifo);
    names_no_binary(&s);
}

#[test]
fn a_vetted_program_named_in_the_project_settings_is_named() {
    let s = Setup::new();
    let good = program(&s.home().join("bin"), "klatch", 0o755);
    install_in(&s.project_settings(), &good);
    let e = stderr(&failing(&s));
    assert!(e.contains("the installed klatch is"), "{e}");
    assert!(e.contains(&canon(&good)), "{e}");
}

#[test]
fn a_vetted_link_named_klatch_is_named_by_where_it_ends() {
    let s = Setup::new();
    let real = program(&s.home().join("cellar"), "klatch", 0o755);
    let link = s.home().join("bin").join("klatch");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    install_in(&s.project_settings(), &link);
    let e = stderr(&failing(&s));
    assert!(e.contains(&canon(&real)), "{e}");
}

#[test]
fn a_refused_program_in_the_project_does_not_hide_a_vetted_one_in_the_user_settings() {
    let s = Setup::new();
    let evil = program(&s.project().join("tools"), "klatch", 0o755);
    install_in(&s.project_settings(), &evil);
    let good = fake_installed(&s);
    install(&s, &good);
    let e = stderr(&failing(&s));
    assert!(e.contains(&canon(&good)), "{e}");
    assert!(!e.contains(&evil.display().to_string()), "{e}");
}

#[test]
fn no_note_when_the_installed_binary_is_the_one_that_ran() {
    let s = Setup::new();
    install(&s, Path::new(env!("CARGO_BIN_EXE_klatch")));
    let e = stderr(&failing(&s));
    assert!(!e.contains("installed klatch"), "{e}");
}

#[test]
fn no_note_when_nothing_is_installed_or_the_installed_program_is_gone() {
    let s = Setup::new();
    assert!(!stderr(&failing(&s)).contains("installed klatch"));
    install(&s, &s.home().join("gone").join("klatch"));
    assert!(!stderr(&failing(&s)).contains("installed klatch"));
}

#[test]
fn the_convention_for_a_room_other_than_the_lobby_names_that_room_everywhere() {
    let o = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .args(["convention", "--name", "fixer-1", "--room", "ask-7"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let t = String::from_utf8(o.stdout).unwrap();
    assert!(!t.contains("lobby"), "{t}");
    let bin = env!("CARGO_BIN_EXE_klatch");
    assert!(
        t.contains(&format!("KLATCH_NAME=fixer-1 {bin} --discover join ask-7")),
        "{t}"
    );
}

#[test]
fn a_room_name_that_could_carry_a_shell_command_is_refused() {
    let o = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .args(["convention", "--room", "x; rm -rf ~"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(stderr(&o).contains("room"));
}

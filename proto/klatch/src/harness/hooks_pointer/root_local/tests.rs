use super::*;
use crate::store::test_dir::TestDir;
use std::fs;

struct Fx {
    _t: TestDir,
    base: PathBuf,
    main: PathBuf,
}

fn fx() -> Fx {
    let t = TestDir::new("root-local");
    let base = fs::canonicalize(&*t).unwrap();
    let main = base.join("main");
    fs::create_dir_all(main.join(".git")).unwrap();
    fs::create_dir_all(main.join("sub")).unwrap();
    Fx { _t: t, base, main }
}

/// A worktree of the repository whose git directory is `common`, as `git worktree add` lays it out.
fn worktree(f: &Fx, common: &Path, name: &str) -> PathBuf {
    let wt = f.base.join(name);
    let admin = common.join("worktrees").join(name);
    fs::create_dir_all(&admin).unwrap();
    fs::create_dir_all(wt.join("sub")).unwrap();
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    fs::write(
        admin.join("gitdir"),
        format!("{}\n", wt.join(".git").display()),
    )
    .unwrap();
    fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    wt
}

fn file_of(root: &Path) -> Option<PathBuf> {
    Some(root.join(".claude").join("settings.local.json"))
}

#[test]
fn a_worktree_and_its_subdirectory_read_the_main_checkouts_file() {
    let f = fx();
    let wt = worktree(&f, &f.main.join(".git"), "wt");
    assert_eq!(root_local_settings(&wt, None), file_of(&f.main));
    assert_eq!(root_local_settings(&wt.join("sub"), None), file_of(&f.main));
}

#[test]
fn a_subdirectory_reads_the_repository_roots_file_and_the_root_has_no_second_one() {
    let f = fx();
    assert_eq!(
        root_local_settings(&f.main.join("sub"), None),
        file_of(&f.main)
    );
    assert_eq!(root_local_settings(&f.main, None), None);
    assert_eq!(root_local_settings(&f.base, None), None, "no repository");
}

#[test]
fn a_root_that_is_home_is_left_alone() {
    let f = fx();
    let wt = worktree(&f, &f.main.join(".git"), "wt");
    assert_eq!(root_local_settings(&wt, Some(&f.main)), None);
    assert_eq!(
        root_local_settings(&f.main.join("sub"), Some(&f.main)),
        None
    );
}

#[test]
fn a_submodule_keeps_to_itself() {
    let f = fx();
    let module = f.main.join("sm");
    let gitdir = f.main.join(".git/modules/sm");
    fs::create_dir_all(&gitdir).unwrap();
    fs::create_dir_all(module.join("sub")).unwrap();
    fs::write(module.join(".git"), "gitdir: ../.git/modules/sm\n").unwrap();
    assert_eq!(root_local_settings(&module, None), None);
    assert_eq!(
        root_local_settings(&module.join("sub"), None),
        file_of(&module)
    );
}

#[test]
fn a_directory_the_repository_does_not_list_borrows_nothing() {
    let f = fx();
    let wt = worktree(&f, &f.main.join(".git"), "wt");
    let other = f.base.join("other");
    fs::create_dir_all(&other).unwrap();
    fs::copy(wt.join(".git"), other.join(".git")).unwrap();
    assert_eq!(root_local_settings(&other, None), None);
}

#[test]
fn a_worktree_of_a_bare_repository_under_another_name_has_no_main_checkout() {
    let f = fx();
    let wt = worktree(&f, &f.base.join("bare.git"), "wt");
    assert_eq!(root_local_settings(&wt, None), None);
}

#[test]
fn a_fifo_or_oversized_git_pointer_gives_nothing_and_does_not_hang() {
    let f = fx();
    let big = f.base.join("big");
    fs::create_dir_all(&big).unwrap();
    fs::write(big.join(".git"), "a".repeat(10_000)).unwrap();
    assert_eq!(root_local_settings(&big, None), None);
    let pipe = f.base.join("pipe");
    fs::create_dir_all(&pipe).unwrap();
    let path = std::ffi::CString::new(pipe.join(".git").to_str().unwrap()).unwrap();
    // SAFETY: a NUL-terminated path that lives for the call
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    assert_eq!(root_local_settings(&pipe, None), None);
}

#[test]
fn a_root_owned_by_another_user_is_not_mine() {
    // SAFETY: geteuid has no preconditions and cannot fail
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    assert!(!owned_by_me(Path::new("/")));
    let f = fx();
    assert!(owned_by_me(&f.main));
    assert!(owned_by_me(&f.main.join("not-there")));
}

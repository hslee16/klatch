//! #2939: the hand-over stand-in does not outlive a killed test process. This runs the test binary again as that process.

use super::*;

/// Set for the copy of this test program that runs the hand-over stand-in for the test below to kill.
const ORPHAN_DIR: &str = "KLATCH_TEST_ORPHAN_DIR";

/// The process the next test kills: it starts the hand-over stand-in on FIFOs nothing ever opens and waits on it.
#[test]
fn orphan_parent_of_the_hand_over_stand_in() {
    let Some(d) = std::env::var_os(ORPHAN_DIR).map(PathBuf::from) else {
        return;
    };
    let (exit, hold) = (d.join("exit"), d.join("hold"));
    for fifo in [&exit, &hold] {
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo");
    }
    let body = format!(
        "echo $$ > '{}'\n{}",
        d.join("pid").display(),
        hand_over_script(&hold, &d.join("t"), &exit)
    );
    let ps = fake_ps(&d, &body);
    // the real run, with a timeout nothing here reaches
    let limits = Limits {
        timeout: Duration::from_secs(3600),
        cap: 1 << 20,
    };
    let _ = run_ps(
        ps.program.as_deref().unwrap(),
        &ps.pre_args,
        &["-A"],
        limits,
    );
}

/// #2939: a test process that is killed leaves no stand-in behind. Every process the stand-in started is in its
/// process group, so an empty group means all of them are gone.
#[test]
fn the_hand_over_stand_in_gives_up_when_its_test_process_is_killed() {
    use std::os::unix::process::CommandExt;
    let d = dir("orphan");
    fs_write(&d.join("t"), TABLE);
    let module = module_path!().split_once("::").unwrap().1;
    let mut parent = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("{module}::orphan_parent_of_the_hand_over_stand_in"),
        ])
        .env(ORPHAN_DIR, d.join("t").parent().unwrap())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let group = -(parent.id() as i32);
    let until = Instant::now() + Duration::from_secs(20);
    let pid_written = || std::fs::read_to_string(d.join("pid")).is_ok_and(|s| s.ends_with('\n'));
    while !pid_written() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    let started = pid_written();
    parent.kill().unwrap();
    parent.wait().unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    // SAFETY: signal 0 to a process group this test made only asks whether it has a member.
    while unsafe { libc::kill(group, 0) } == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let left = unsafe { libc::kill(group, 0) } == 0;
    if left {
        unsafe { libc::kill(group, libc::SIGKILL) };
    }
    assert!(started, "the stand-in never started");
    assert!(!left, "the stand-in outlived its test process");
}

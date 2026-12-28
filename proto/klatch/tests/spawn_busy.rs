//! A test that runs a program it has just written waits out ETXTBSY instead of failing (#3215).

mod common;

use common::retry_while_busy;
use std::io::{Error, ErrorKind};

#[test]
fn a_busy_program_is_started_once_it_is_free() {
    let mut tries = 0;
    let got = retry_while_busy(|| {
        tries += 1;
        if tries < 3 {
            Err(Error::from(ErrorKind::ExecutableFileBusy))
        } else {
            Ok(tries)
        }
    });
    assert_eq!(got.unwrap(), 3);
}

#[test]
fn any_other_failure_to_start_is_returned_at_once() {
    let mut tries = 0;
    let got: std::io::Result<()> = retry_while_busy(|| {
        tries += 1;
        Err(Error::from(ErrorKind::NotFound))
    });
    assert_eq!(got.unwrap_err().kind(), ErrorKind::NotFound);
    assert_eq!(tries, 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_still_open_for_writing_starts_when_the_writer_lets_go() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = common::test_dir::TestDir::new("busy");
    let program = dir.join("program");
    std::fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let writer = std::fs::OpenOptions::new()
        .append(true)
        .open(&program)
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(writer);
    });
    let status = retry_while_busy(|| std::process::Command::new(&program).status()).unwrap();
    release.join().unwrap();
    assert!(status.success());
}

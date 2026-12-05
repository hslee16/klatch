//! The tests of `keys::linux` that start a child of the test binary, so they may change the process environment the
//! code under test reads (`PATH`, the bus address) without racing the other tests. A file of its own because the
//! program-start guard lists the test-only files that may run a program chosen at run time (`tests/telemetry_guard`).

use super::*;

/// Runs only inside the child that `detect_reads_the_bus_and_the_path_of_the_process` starts, which gives it a
/// `PATH` with a stand-in `secret-tool` first and a bus address (or none). Alone it does nothing.
#[test]
#[ignore = "started by detect_reads_the_bus_and_the_path_of_the_process with an environment of its own"]
fn detect_child() {
    let Some(dir) = std::env::var_os("KLATCH_DETECT_CHILD") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        assert!(SecretService::detect("store-a").is_none());
        assert!(SecretService::detect_in("other", "store-a").is_none());
        assert!(!dir.join("args").exists(), "no bus, so no call at all");
        return;
    }
    let svc = SecretService::detect("store-a").expect("a stand-in that answers is a service");
    assert_eq!(svc.service, "klatch");
    assert_eq!(svc.get("store-a").unwrap().unwrap().expose(), &[9; KEY_LEN]);
    let svc = SecretService::detect_in("other", "store-a").expect("detect_in finds it too");
    assert_eq!(svc.service, "other");
    assert_eq!(svc.get("store-a").unwrap().unwrap().expose(), &[9; KEY_LEN]);
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert_eq!(
        args.lines().collect::<Vec<_>>(),
        [
            "lookup service klatch name store-a",
            "lookup service other name store-a"
        ]
    );
}

/// `detect` and `detect_in` read the process's own bus address and `PATH`, which a test cannot change in this
/// process without racing the others, so a child of this test binary runs `detect_child` with an environment made
/// for it. Both the answer of a service that is there and the refusal when there is no bus are pinned.
#[test]
fn detect_reads_the_bus_and_the_path_of_the_process() {
    for bus in [true, false] {
        let body = format!(
            "echo \"$*\" >> \"$(dirname \"$0\")/args\"\necho {}",
            hex(&[9; KEY_LEN]).as_str()
        );
        let (path, dir) = super::tests::fake(&body);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "keys::linux::survivor_tests::detect_child",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("KLATCH_DETECT_CHILD", &*dir)
            .env("PATH", path);
        if bus {
            child.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent");
        } else {
            child.env_remove("DBUS_SESSION_BUS_ADDRESS");
        }
        let out = child.output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "bus {bus}: {text}");
        assert!(text.contains("1 passed"), "the child did not run: {text}");
    }
}

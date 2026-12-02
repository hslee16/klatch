//! What counts as shipped code in a source file (#1833): everything but the items a `#[cfg(test)]` gates, wherever they
//! stand. Code after a test module, or after a test function, is shipped and is read like the rest.

use super::{SKIPS, daemon_problems, shipped_code, tls_problems};

const TEST_MODULE_FIRST: &str = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn t() { let _ = rustls::ServerConfig::builder(); dangerous(); }\n}\n";

#[test]
fn rustls_after_a_test_module_is_read() {
    let text =
        format!("{TEST_MODULE_FIRST}fn f() {{ let _ = rustls::ServerConfig::builder(); }}\n");
    assert!(
        tls_problems("src/x.rs", &text)
            .iter()
            .any(|p| p.contains("names rustls")),
        "{:?}",
        tls_problems("src/x.rs", &text)
    );
}

#[test]
fn a_way_to_skip_a_check_after_a_test_module_is_read() {
    let skip = SKIPS[0];
    let text = format!("{TEST_MODULE_FIRST}fn f() {{ let _ = {skip}; }}\n");
    assert!(
        tls_problems("src/x.rs", &text)
            .iter()
            .any(|p| p.contains(skip)),
        "{:?}",
        tls_problems("src/x.rs", &text)
    );
}

#[test]
fn the_test_module_itself_is_still_left_out() {
    assert!(tls_problems("src/x.rs", TEST_MODULE_FIRST).is_empty());
    assert!(!shipped_code(TEST_MODULE_FIRST).contains("rustls"));
    assert!(shipped_code(TEST_MODULE_FIRST).contains("fn a()"));
}

#[test]
fn line_numbers_stay_those_of_the_file() {
    let text = format!("{TEST_MODULE_FIRST}fn f() {{ let _ = rustls::X; }}\n");
    let problems = tls_problems("src/x.rs", &text);
    assert!(
        problems.iter().any(|p| p.contains("src/x.rs:6:")),
        "{problems:?}"
    );
}

const DAEMON_OK: &str =
    "fn run() { let _ = UnixListener::bind(p); let _ = UnixStream::connect(p); }\n";

#[test]
fn the_daemon_checks_read_code_after_a_test_function() {
    assert_eq!(daemon_problems(DAEMON_OK), Vec::<String>::new());
    for (what, tail) in [
        (
            "a second listener",
            "fn b() { let _ = UnixListener::bind(q); }\n",
        ),
        (
            "a second probe",
            "fn b() { let _ = UnixStream::connect(q); }\n",
        ),
        ("a TCP socket", "fn b() { let _ = TcpSocket::new_v4(); }\n"),
        ("a wildcard address", "fn b() { let _ = \"0.0.0.0:1\"; }\n"),
    ] {
        let text = format!("{DAEMON_OK}#[cfg(test)]\nfn t() {{ let _ = 1; }}\n{tail}");
        assert!(!daemon_problems(&text).is_empty(), "accepted: {what}");
    }
}

#[test]
fn the_daemon_checks_leave_the_test_items_out() {
    let text = format!(
        "{DAEMON_OK}#[cfg(test)]\nfn t() {{ let _ = UnixListener::bind(q); let _ = TcpStream::connect(a); }}\n"
    );
    assert_eq!(daemon_problems(&text), Vec::<String>::new());
}

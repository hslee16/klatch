//! The tests of the allowances: the exact-line network allowances, the one file that may name each socket type, and the
//! declarations that keep those files out of a default build. Moved here from `no_telemetry.rs` (#1441, a
//! behaviour-preserving split by responsibility).

use super::allowed::{NET_ALLOWED, NetAllowance, net_allowance_for, net_problems};
use super::{
    CLIENT_CONNECTS, SESSION_INBOX, SOCKETS, all_sources, corpus, declared_under_cfg_test,
    manifest, may_connect_tcp, may_connect_unix_socket, may_open_loopback_socket, module_name,
    never, parent_text, rel_of, socket_allowed,
};
use crate::net_scan;

impl NetAllowance {
    /// How many lines of `text` are exactly this allowance's line, a trailing `//` comment aside.
    fn hits_in(&self, text: &str) -> usize {
        text.lines()
            .filter(|l| l.split("//").next().unwrap_or("").trim() == self.line)
            .count()
    }
}

/// Every allowance names a file that exists, and its line occurs exactly once there: a stale or widened entry fails.
#[test]
fn every_network_allowance_matches_exactly_one_real_line() {
    for a in NET_ALLOWED {
        let text = std::fs::read_to_string(manifest(a.file))
            .unwrap_or_else(|_| panic!("{} is allowed but does not exist", a.file));
        let hits = a.hits_in(&text);
        assert_eq!(hits, a.count, "{}: the allowed line {:?}", a.file, a.line);
        assert!(a.reason.len() > 40, "{}: a reason is needed", a.file);
        assert!(
            a.test_only,
            "{}: only a test fixture may be allowed here",
            a.file
        );
        let declared_test =
            parent_text(a.file).is_some_and(|t| declared_under_cfg_test(&t, module_name(a.file)));
        assert!(
            a.file.starts_with("tests/") || declared_test,
            "{}: not a test crate and not declared #[cfg(test)] by its parent",
            a.file
        );
    }
}

/// The same line in another file, or a changed line, is not the allowed line.
fn assert_allowance_is_exact(a: &NetAllowance, declared: &dyn Fn(&str) -> Option<String>) {
    let (file, line) = (a.file, a.line);
    assert!(
        net_allowance_for(file, &format!("    {line}  "), declared).is_some(),
        "{line}"
    );
    for other in corpus::NOT_THE_ALLOWED_FILE {
        assert!(
            net_allowance_for(other, line, declared).is_none(),
            "{other}: {line}"
        );
    }
    // a changed line, or a second call on it, is not the allowed line
    let swapped = line
        .replace("net::", "net2::")
        .replace("AF_UNIX", "AF_INET")
        .replace("SOCK_STREAM", "SOCK_DGRAM");
    for changed in [
        format!("{line} libc::connect(1, 2, 3);"),
        format!("{line}x"),
        swapped,
    ] {
        if changed != line {
            assert!(
                net_allowance_for(file, &changed, declared).is_none(),
                "{changed}"
            );
        }
    }
}

/// The allowance is for one line of one file, declared one way. It is the whole list, and growing it is a deliberate act.
#[test]
fn the_network_allowance_is_seven_exact_lines_and_covers_nothing_else() {
    assert_eq!(
        NET_ALLOWED.len(),
        7,
        "a new allowance needs a review and this number changed"
    );
    for a in NET_ALLOWED {
        // the parent of each file declares the module under its own name
        let name = module_name(a.file).to_string();
        let declared = |_: &str| Some(format!("#[cfg(test)]\nmod {name};\n"));
        let plain = |_: &str| Some(format!("mod {name};\n"));
        assert_allowance_is_exact(a, &declared);
        // a module file needs its parent to declare it under cfg(test); a test crate (under tests/) is its own root
        if !a.file.starts_with("tests/") {
            assert!(
                net_allowance_for(a.file, a.line, &plain).is_none(),
                "declared without cfg(test)"
            );
            assert!(
                net_allowance_for(a.file, a.line, &never).is_none(),
                "not declared"
            );
        }
        // and every other network call in the allowed file is still a problem
        for call in corpus::CALLS_IN_AN_ALLOWED_FILE {
            assert!(
                !net_problems(a.file, &format!("{call}\n"), &declared).is_empty(),
                "{call}"
            );
        }
    }
}

/// `std::net` is read by paths (a `use` tree, braces and all, or an inline path), not by lines of text: only addresses may
/// come out of it, apart from the allowances.
#[test]
fn std_net_is_only_used_to_read_addresses() {
    for (path, text) in all_sources() {
        let rel = rel_of(&path);
        if may_open_loopback_socket(&rel) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for line in super::std_net_socket_paths(&rel, &text) {
            let raw = lines.get(line.wrapping_sub(1)).copied().unwrap_or("");
            assert!(
                net_allowance_for(&rel, raw, &parent_text).is_some(),
                "{}:{line}: {raw}",
                path.display()
            );
        }
    }
}

/// The allowance for `TcpStream` is for one file, declared one way; the same file elsewhere or another file is not it.
#[test]
fn only_the_client_http_file_may_name_a_tcp_stream() {
    assert!(may_connect_tcp("src/client/http.rs"));
    for other in [
        "src/client/socket.rs",
        "src/client.rs",
        "src/jev/http.rs",
        "src/gateway/http.rs",
        "src/client/http/tests.rs",
    ] {
        assert!(!may_connect_tcp(other), "{other}");
    }
}

/// Each client connect may name only its own socket type, and the two allowances are the whole list.
#[test]
fn each_client_connect_may_name_only_its_own_socket_type() {
    assert_eq!(CLIENT_CONNECTS.len(), 2);
    for c in CLIENT_CONNECTS {
        // the declaration that keeps the file optional names the feature that no default build turns on
        assert!(
            c.attr.contains(&format!("feature = \"{}\"", c.feature)),
            "{}",
            c.file
        );
        for socket in SOCKETS {
            let allowed = socket_allowed(c.file, socket);
            assert_eq!(allowed, socket == c.socket, "{}: {socket}", c.file);
        }
    }
    assert!(may_connect_unix_socket("src/client/socket.rs"));
    assert!(!may_connect_unix_socket("src/client/http.rs"));
}

/// The session inbox connect (#3168) is one shipped file that names `UnixStream` and nothing else of the kind, takes its path
/// from the environment, connects once, and has no listener, no bind and no network path.
#[test]
fn the_session_inbox_connect_is_one_file_that_names_only_unixstream_and_reads_its_path_from_the_environment()
 {
    assert_eq!(SESSION_INBOX.len(), 1);
    for c in SESSION_INBOX {
        for socket in SOCKETS {
            assert_eq!(
                socket_allowed(c.file, socket),
                socket == c.socket,
                "{}: {socket}",
                c.file
            );
        }
        let text = std::fs::read_to_string(manifest(c.file)).unwrap();
        assert!(
            text.contains(c.env),
            "{}: the path comes from {}",
            c.file,
            c.env
        );
        assert_eq!(
            text.matches("UnixStream::connect(").count(),
            1,
            "{}",
            c.file
        );
        for banned in [
            "UnixListener",
            "UnixDatagram",
            "TcpStream",
            "std::net::",
            "bind(",
            "listen(",
            "libc",
        ] {
            assert!(!text.contains(banned), "{}: {banned}", c.file);
        }
    }
    assert!(may_connect_unix_socket("src/commands/wake_inbox.rs"));
    assert!(!may_connect_unix_socket("src/commands/wait.rs"));
    assert!(!may_connect_unix_socket("src/commands/wake_inbox_tests.rs"));
}

/// Declarations are read from tokens: a comment, odd spacing or a second declaration cannot fake the one that is
/// required (#1783).
#[test]
fn a_declaration_is_read_from_tokens_and_must_be_the_only_one() {
    let survivor = |text: &str| declared_under_cfg_test(text, "survivor_tests");
    // the commented-out attribute trick, a line comment, a string; a second declaration, unconditional or not
    for faked in [
        "/*\n#[cfg(test)]\n#[ */\nmod survivor_tests;\n",
        "// #[cfg(test)]\nmod survivor_tests;\n",
        "const S: &str = \"#[cfg(test)]\";\nmod survivor_tests;\n",
        "#[cfg(test)]\nmod survivor_tests;\nmod survivor_tests;\n",
        "mod survivor_tests;\n#[cfg(test)]\nmod survivor_tests;\n",
    ] {
        assert!(!survivor(faked), "{faked}");
    }
    // spacing and other attributes between are fine
    assert!(survivor(
        "#[ cfg ( test ) ]\n#[allow(dead_code)]\npub(crate) mod survivor_tests ;\n"
    ));
    // the feature declarations of the client files
    let attr = "cfg(all(unix, feature = \"client-socket\"))";
    let socket = |text: &str| net_scan::declared_with_attr(text, "socket", attr);
    let ok = "#[cfg(all(unix, feature = \"client-socket\"))]\nmod socket;\n";
    assert!(socket(ok));
    for faked in [
        "/*\n#[cfg(all(unix, feature = \"client-socket\"))]\n#[ */\nmod socket;\n".to_string(),
        format!("{ok}mod socket;\n"),
        "mod socket;\n".to_string(),
    ] {
        assert!(!socket(&faked), "{faked}");
    }
    // the real parents still pass
    assert!(may_connect_unix_socket("src/client/socket.rs"));
    assert!(may_connect_tcp("src/client/http.rs"));
}

/// #2872: the peer check's extern declarations are allowed in the client's Unix socket file and nowhere else.
#[test]
fn the_peer_check_externs_are_allowed_only_in_the_client_socket_file() {
    let text = "unsafe extern \"C\" {\n    fn getsockopt(fd: i32) -> i32;\n}\n";
    assert!(net_problems("src/client/socket.rs", text, &|_| None).is_empty());
    assert!(!net_problems("src/client/http.rs", text, &|_| None).is_empty());
}

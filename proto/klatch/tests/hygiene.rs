//! Cryptographic hygiene (#162, R36): no home-grown primitives anywhere in the workspace, and `unsafe` only where it
//! has been looked at. A grep, not a proof: it catches the careless case, and review catches the rest.

mod net_scan;

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Whether the directory is a crate of the workspace (it has a manifest and is not the build output).
fn is_crate(p: &Path) -> bool {
    p.is_dir() && p.join("Cargo.toml").exists() && p.file_name().is_some_and(|n| n != "target")
}

/// Test modules kept in their own files (`src/.../tests/*.rs`, `tests.rs`) are not shipped code.
fn is_shipped(p: &Path) -> bool {
    let s = p.to_string_lossy();
    !s.contains("/tests/") && !s.ends_with("/tests.rs")
}

/// Every `.rs` file under a crate's `src`, excluding the build output.
fn sources() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(workspace_root()).unwrap().flatten() {
        if is_crate(&entry.path()) {
            walk(&entry.path().join("src"), &mut files);
        }
    }
    files
        .into_iter()
        .filter(|p| is_shipped(p))
        .map(|p| {
            let t = std::fs::read_to_string(&p).unwrap_or_default();
            (p, t)
        })
        .collect()
}

/// What the unsafe guard reads: the shipped sources, each crate's build script, which runs on the machine that
/// builds (#2471), and each crate's `examples/` (#2481). Not `tests/` or `fuzz/`.
fn unsafe_sources() -> Vec<(PathBuf, String)> {
    let mut all = sources();
    for entry in std::fs::read_dir(workspace_root()).unwrap().flatten() {
        let script = entry.path().join("build.rs");
        if is_crate(&entry.path()) && script.exists() {
            let text = std::fs::read_to_string(&script).unwrap();
            all.push((script, text));
        }
        if is_crate(&entry.path()) {
            let mut examples = Vec::new();
            walk(&entry.path().join("examples"), &mut examples);
            for p in examples {
                let t = std::fs::read_to_string(&p).unwrap_or_default();
                all.push((p, t));
            }
        }
    }
    all
}

/// The name in a `fn name(`or `fn name<` on this line, if there is one.
fn fn_name(line: &str) -> Option<&str> {
    let rest = line.split("fn ").nth(1)?;
    let end = rest.find(['(', '<'])?;
    Some(rest[..end].trim())
}

/// The non-comment lines of the shipped code of one file, numbered from 1 and trimmed at the start. What a
/// `#[cfg(test)]` gates is left out, so a test may name what the code may not; the code after it is read (#2465).
fn code_lines(text: &str) -> Vec<(usize, String)> {
    net_scan::shipped_code(text)
        .lines()
        .enumerate()
        .map(|(n, line)| (n + 1, line.trim_start().to_string()))
        .filter(|(_, t)| !t.starts_with("//"))
        .collect()
}

/// The lines of one file that define something named like a primitive, or an S-box table.
fn home_grown_lines(text: &str) -> Vec<(usize, String)> {
    code_lines(text)
        .into_iter()
        .filter(|(_, t)| fn_name(t).is_some_and(is_home_grown_name) || is_sbox(t))
        .collect()
}

const FORBIDDEN: [&str; 19] = [
    "encrypt",
    "decrypt",
    "seal",
    "unseal",
    "cipher",
    "hmac",
    "sha1",
    "sha2",
    "sha256",
    "sha512",
    "md5",
    "aes",
    "chacha",
    "salsa",
    "xor_cipher",
    "rot13",
    "kdf",
    "pbkdf",
    "derive_key",
];

/// helpers that only call the audited crates: they ask SQLCipher its version, and seal a message body or payload
/// through `klatch::keys::protect_text`
const REVIEWED: [&str; 3] = ["cipher_version", "seal_body", "seal_text"];

/// Whether a function of this name is named like a primitive and is not one of the reviewed helpers.
fn is_home_grown_name(name: &str) -> bool {
    let hit = FORBIDDEN
        .iter()
        .any(|f| name == *f || name.starts_with(&format!("{f}_")));
    hit && !REVIEWED.contains(&name)
}

fn is_sbox(t: &str) -> bool {
    t.contains("const SBOX") || t.contains("static SBOX")
}

#[test]
fn nothing_defines_its_own_cipher_hash_mac_or_key_derivation() {
    let mut found = Vec::new();
    for (path, text) in sources() {
        found.extend(
            home_grown_lines(&text)
                .into_iter()
                .map(|(n, t)| format!("{}:{}: {}", path.display(), n, t)),
        );
    }
    assert!(found.is_empty(), "home-grown crypto?\n{}", found.join("\n"));
}

#[test]
fn the_name_check_catches_what_it_is_meant_to_and_lets_ordinary_names_through() {
    assert_eq!(fn_name("pub fn encrypt(x: u8)"), Some("encrypt"));
    assert_eq!(fn_name("fn seal_block<T>(x: T)"), Some("seal_block"));
    assert_eq!(
        fn_name("    pub fn sealed_labels(&self)"),
        Some("sealed_labels")
    );
    assert_eq!(fn_name("let x = 3;"), None);
}

/// main.rs of both binaries: lowering the core dump limit. The harness module: the process table. The daemon (#102):
/// the peer-credential calls, umask, signal handlers and poll, all libc. The admin passphrase prompt (#1233): termios
/// and read on a terminal descriptor. The tests that drive the binary on a pseudo-terminal (openpty, setsid, poll).
/// The mutual TLS listener (#108), three libc calls with nothing around them: `socketpair` for the in-process pair
/// (`loopback.rs`), `poll` over two descriptors (`tls_bridge.rs`), and `geteuid` for the key file's owner check
/// (`tls.rs`). The WebSocket route (#112): one `poll` over one descriptor (`wire_ws.rs`). The key custody (#2252): one
/// `geteuid` (no arguments, cannot fail) for the owner check of a key file or bundle, judged on the open descriptor
/// (`keys/key.rs`). Child supervision (#2698, #2554): one `kill` of a child's process group on a timeout, for the judge child
/// and the version probe (`gateway/claude_judge_kill.rs`). The client socket's server uid check (#2872): `geteuid`, and `getsockopt` SO_PEERCRED or `getpeereid` on the connected fd (`client/socket.rs`). The `init` menus (#3482): a SIGINT handler that shows the cursor again, with `write`, `signal`
/// and `raise` only (`init/prompt.rs`). Nothing else.
const UNSAFE_ALLOWED: [&str; 18] = [
    "klatch/src/keys/key.rs",
    "klatch-server/src/loopback.rs",
    "klatch-server/src/tls_bridge.rs",
    "klatch-server/src/tls.rs",
    "klatch-server/src/wire_ws.rs",
    "klatch/src/proof/tty.rs",
    "klatch/tests/common/",
    "klatch-bench/src/pty.rs",
    "klatch/src/main.rs",
    "klatch-server/src/main.rs",
    "klatch-server/src/daemon.rs",
    "klatch-server/src/daemon_peer.rs",
    "klatch-server/src/daemon_signals.rs",
    "klatch-server/src/daemon_fds.rs",
    "klatch/src/harness/",
    "klatch/src/gateway/claude_judge_kill.rs",
    "klatch/src/client/socket.rs",
    "klatch/src/init/prompt.rs",
];

/// The lines, numbered from 1, on which the shipped code of one file has the keyword `unsafe`, whatever follows it: a
/// block, `fn`, `extern`, `trait`, `impl` or an attribute (#2471). It reads tokens, so a comment, a string and the name
/// `r#unsafe` are not the keyword, and the layout does not matter. It cannot see an `unsafe` that a macro of another
/// crate writes.
fn unsafe_lines(text: &str) -> std::collections::BTreeSet<usize> {
    let tokens = net_scan::tokenize(text);
    let gated = net_scan::test_item_ranges(&tokens);
    tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.raw && matches!(&t.kind, net_scan::Kind::Id(w) if w == "unsafe"))
        .filter(|(k, _)| !gated.iter().any(|&(first, last)| first <= *k && *k <= last))
        .map(|(_, t)| t.line)
        .collect()
}

/// The `file:line` of every unreviewed use of `unsafe` in the file `rel`.
fn unreviewed_unsafe(rel: &str, text: &str) -> Vec<String> {
    if UNSAFE_ALLOWED.iter().any(|a| rel.contains(a)) {
        return Vec::new();
    }
    unsafe_lines(text)
        .into_iter()
        .map(|n| format!("{rel}:{n}"))
        .collect()
}

#[test]
fn unsafe_code_is_only_where_it_was_reviewed() {
    let mut found = Vec::new();
    for (path, text) in unsafe_sources() {
        let rel = path
            .strip_prefix(workspace_root())
            .unwrap()
            .to_string_lossy()
            .into_owned();
        found.extend(unreviewed_unsafe(&rel, &text));
    }
    assert!(found.is_empty(), "unreviewed unsafe code: {found:?}");
}

/// Items a `#[cfg(test)]` gates, each followed in a planted file by shipped code (#2465).
const TEST_ITEMS: [&str; 6] = [
    "#[cfg(test)]\nconst N: u8 = 1;\n",
    "#[cfg(test)]\nuse a::b;\n",
    "#[cfg(test)]\nfn t() {}\n",
    "#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n",
    "#[cfg(test)]\n#[path = \"x_tests.rs\"]\nmod tests;\n",
    "// a comment that only names #[cfg(test)]\n",
];

/// Every way to write the keyword that a one-line substring match could miss or did catch, with the line (from 1) it
/// stands on (#2471).
const UNSAFE_SPELLINGS: [(&str, usize); 13] = [
    ("fn f() { unsafe { g() } }\n", 1),
    ("fn f() { unsafe{ g() } }\n", 1),
    ("fn f() {\n    unsafe\n    {\n        g()\n    }\n}\n", 2),
    ("fn f() { unsafe /* why */ { g() } }\n", 1),
    ("pub const unsafe fn f() {}\n", 1),
    ("pub unsafe extern \"C\" fn f() {}\n", 1),
    ("unsafe extern \"C\" {\n    fn g();\n}\n", 1),
    ("unsafe extern {\n    fn g();\n}\n", 1),
    ("pub unsafe trait T {}\n", 1),
    ("unsafe impl Send for S {}\n", 1),
    ("#[unsafe(no_mangle)]\nfn f() {}\n", 1),
    (
        "#[cfg_attr(unix, unsafe(link_section = \"x\"))]\nstatic S: u8 = 0;\n",
        1,
    ),
    (
        "macro_rules! m {\n    () => {\n        unsafe{ g() }\n    };\n}\n",
        3,
    ),
];

#[test]
fn every_spelling_of_unsafe_is_found() {
    let missed: Vec<&str> = UNSAFE_SPELLINGS
        .iter()
        .filter(|(text, line)| {
            unreviewed_unsafe("klatch/src/x.rs", text) != [format!("klatch/src/x.rs:{line}")]
        })
        .map(|(text, _)| *text)
        .collect();
    assert!(missed.is_empty(), "missed or misplaced: {missed:#?}");
}

#[test]
fn the_word_unsafe_that_is_not_the_keyword_is_let_through() {
    let text = "#![forbid(unsafe_code)]\n// unsafe { g() }\n/* unsafe fn f() {}\n   unsafe impl */\n\
                fn f() { let a = \"unsafe { g() }\"; let b = r#\"\nunsafe fn x\n\"#; let r#unsafe = 1; }\n";
    assert_eq!(
        unreviewed_unsafe("klatch/src/x.rs", text),
        Vec::<String>::new()
    );
}

#[test]
fn the_unsafe_guard_reads_build_scripts() {
    let read: Vec<PathBuf> = unsafe_sources().into_iter().map(|(p, _)| p).collect();
    assert!(
        read.contains(&workspace_root().join("klatch/build.rs")),
        "build.rs runs on the machine that builds: its unsafe is reviewed too"
    );
}

#[test]
fn the_unsafe_guard_reads_examples() {
    let read: Vec<PathBuf> = unsafe_sources().into_iter().map(|(p, _)| p).collect();
    assert!(
        read.contains(&workspace_root().join("klatch-server/examples/issue_test_credential.rs")),
        "an example is code that runs on a developer machine: its unsafe is reviewed too (#2481)"
    );
}

#[test]
fn unsafe_after_a_test_only_item_is_found() {
    for item in TEST_ITEMS {
        let text = format!("fn a() {{}}\n{item}fn f() {{ unsafe {{ g() }} }}\n");
        let line = text.lines().count();
        assert_eq!(
            unreviewed_unsafe("klatch/src/x.rs", &text),
            [format!("klatch/src/x.rs:{line}")],
            "{text}"
        );
    }
}

#[test]
fn a_primitive_after_a_test_only_item_is_found() {
    for item in TEST_ITEMS {
        for planted in ["fn encrypt(x: u8) {}", "const SBOX: [u8; 1] = [0];"] {
            let text = format!("fn a() {{}}\n{item}{planted}\n");
            let line = text.lines().count();
            assert_eq!(
                home_grown_lines(&text),
                [(line, planted.to_string())],
                "{text}"
            );
        }
    }
}

#[test]
fn what_a_test_only_item_holds_is_still_left_out() {
    let text = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn encrypt() { unsafe { g() } }\n    const SBOX: u8 = 0;\n}\n\
                #[cfg(test)]\nunsafe fn seal() {}\nfn b() {}\n";
    assert!(unreviewed_unsafe("klatch/src/x.rs", text).is_empty());
    assert!(home_grown_lines(text).is_empty());
}

#[test]
fn the_key_type_wipes_and_compares_through_audited_crates() {
    let key =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/keys/key.rs"))
            .unwrap();
    assert!(key.contains("Zeroizing"), "the key is not wiped on drop");
    assert!(
        key.contains("subtle::ConstantTimeEq"),
        "the key is not compared in constant time by an audited crate"
    );
}

#[test]
fn the_later_lines_of_a_literal_in_test_code_define_nothing() {
    let text = "#[cfg(test)]\nmod tests {\n    const S: &str = \"\nfn encrypt(x: u8)\nconst SBOX\n\";\n}\n";
    assert_eq!(home_grown_lines(text), Vec::<(usize, String)>::new());
}

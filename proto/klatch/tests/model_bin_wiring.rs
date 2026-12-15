//! #1814: every text that tells the model which klatch command to run names the binary the safe way (the bare
//! `klatch` when PATH finds this binary, `~/...` under HOME, else the escaped absolute path), end to end through the
//! real binary: the session start hook, `klatch convention` and the MCP server's instructions.
mod common;

use common::*;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_klatch");

/// Run the binary with a cleared environment holding only the store and the given HOME and PATH.
fn run(h: &Home, home: &Path, path: Option<&Path>, args: &[&str], stdin: &str) -> Output {
    let mut c = Command::new(BIN);
    c.env_clear()
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", "alice")
        .env("HOME", home)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(p) = path {
        c.env("PATH", p);
    }
    let mut child = c.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o
}

fn out(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn start_hook(h: &Home, home: &Path, path: Option<&Path>) -> String {
    let payload = r#"{"session_id":"s1","hook_event_name":"SessionStart"}"#;
    out(&run(
        h,
        home,
        path,
        &["hook", "--event", "SessionStart"],
        payload,
    ))
}

fn bin_dir() -> PathBuf {
    Path::new(BIN).parent().unwrap().to_path_buf()
}

#[test]
fn the_start_hook_and_convention_name_the_bare_command_when_path_finds_this_binary() {
    let h = Home::new().with_store();
    let dir = bin_dir();
    let t = start_hook(&h, &h.0, Some(&dir));
    assert!(t.contains("klatch --discover wait lobby"), "{t}");
    assert!(!t.contains(BIN), "the full path is in the hook text: {t}");
    let c = out(&run(&h, &h.0, Some(&dir), &["convention"], ""));
    assert!(
        c.contains("KLATCH_NAME=<your-unique-name> klatch --discover join lobby"),
        "{c}"
    );
    assert!(!c.contains(BIN), "{c}");
}

#[test]
fn the_start_hook_and_convention_use_a_tilde_path_under_home() {
    let h = Home::new().with_store();
    let home = bin_dir().parent().unwrap().to_path_buf();
    let rest = Path::new(BIN)
        .strip_prefix(&home)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let t = start_hook(&h, &home, None);
    assert!(
        t.contains(&format!("~/{rest} --discover wait lobby")),
        "{t}"
    );
    assert!(!t.contains(BIN), "{t}");
    let c = out(&run(&h, &home, None, &["convention"], ""));
    assert!(
        c.contains(&format!("~/{rest} --discover join lobby")),
        "{c}"
    );
    assert!(!c.contains(BIN), "{c}");
}

#[test]
fn a_binary_elsewhere_keeps_its_absolute_path_in_the_hook_text() {
    let h = Home::new().with_store();
    let t = start_hook(&h, &h.0, None);
    assert!(t.contains(&format!("{BIN} --discover wait lobby")), "{t}");
}

#[test]
fn the_mcp_instructions_name_the_binary_the_same_way() {
    let h = Home::new();
    let dir = bin_dir();
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
    let o = run(
        &h,
        &h.0,
        Some(&dir),
        &["mcp", "--stdio"],
        &format!("{init}\n"),
    );
    let t = out(&o);
    assert!(t.contains("klatch --discover wait"), "{t}");
    assert!(!t.contains(BIN), "{t}");
}

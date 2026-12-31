//! `init --channel` (#2784): the plan for the channel MCP entry, the KLATCH_NAME env, consent and the `claude` call.
//! A fake `claude` script records its arguments; no real Claude Code file or store is touched.

use super::channel::{McpScope, Request, default_name, valid_seat_name};
use super::*;
use crate::test_dir::TestDir;
use std::io::Cursor;

/// An install directory inside `dir` holding the channel server, as `install.sh` leaves it; returns the `klatch` path.
fn fake_install(dir: &Path) -> PathBuf {
    let bin = dir.join("install");
    std::fs::create_dir_all(&bin).unwrap();
    let server = bin.join("klatch-server");
    std::fs::write(&server, "#!/bin/sh\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin.join("klatch")
}

fn opts(channel: Request) -> Options {
    Options {
        scope: Some(Scope::Project),
        board: None,
        yes: false,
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
        channel: Some(channel),
    }
}

fn request(scope: Option<McpScope>, claude: Option<PathBuf>) -> Request {
    Request {
        scope,
        name: Some("seat-one".into()),
        print: false,
        interactive: true,
        claude,
        klatch_home: Some(PathBuf::from("/data/kh")),
    }
}

/// A fake `claude` that appends its arguments, one per line, to `args.txt` beside it.
fn fake_claude(dir: &Path, exit: i32) -> PathBuf {
    let path = dir.join("claude");
    let log = dir.join("args.txt");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\" >> '{}'; done\nexit {exit}\n",
            log.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn go(o: &Options, project: &Path, answers: &str) -> (String, anyhow::Result<()>) {
    go_as(o, project, &fake_install(project), answers)
}

fn go_as(o: &Options, project: &Path, bin: &Path, answers: &str) -> (String, anyhow::Result<()>) {
    let mut input = Cursor::new(answers.as_bytes().to_vec());
    let mut out = Vec::new();
    let places = Places {
        project_dir: project,
        home: None,
        bin,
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

fn settings(project: &Path) -> Value {
    let text = std::fs::read_to_string(project.join(".claude/settings.local.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn the_default_seat_name_is_the_directory_name_made_safe() {
    assert_eq!(default_name(Path::new("/w/my repo (2)")), "my-repo--2-");
    assert_eq!(default_name(Path::new("/w/klatch")), "klatch");
    assert_eq!(default_name(Path::new("/w/")), "w");
    let long = format!("/w/{}", "a".repeat(80));
    assert_eq!(default_name(Path::new(&long)).len(), 40);
    assert!(valid_seat_name(&default_name(Path::new("/"))));
}

#[test]
fn a_seat_name_is_one_to_forty_safe_characters() {
    assert!(valid_seat_name("a.b_c-1"));
    assert!(!valid_seat_name(""));
    assert!(!valid_seat_name("a b"));
    assert!(!valid_seat_name(&"a".repeat(41)));
}

#[test]
fn consent_runs_claude_with_the_exact_arguments_and_sets_the_name_env() {
    let d = TestDir::new("chan-run");
    let claude = fake_claude(&d, 0);
    // answers: write settings y, run claude y
    let (out, r) = go(
        &opts(request(Some(McpScope::Project), Some(claude))),
        &d,
        "\n\n\ny\ny\n",
    );
    r.unwrap();
    let args = std::fs::read_to_string(d.join("args.txt")).unwrap();
    let got: Vec<&str> = args.lines().collect();
    let server = d.join("install/klatch-server").display().to_string();
    assert_eq!(
        got,
        [
            "mcp",
            "add",
            "--scope",
            "project",
            "--transport",
            "stdio",
            "klatch",
            "-e",
            "KLATCH_HOME=/data/kh",
            "-e",
            "KLATCH_NAME=seat-one",
            "--",
            server.as_str(),
            "channel"
        ]
    );
    assert_eq!(settings(&d)["env"]["KLATCH_NAME"], "seat-one");
    assert!(
        out.contains("claude mcp add --scope project --transport stdio klatch"),
        "{out}"
    );
    assert!(
        out.contains("DO_NOT_TRACK=0 claude --dangerously-load-development-channels server:klatch"),
        "{out}"
    );
    assert!(out.contains("claude.ai"), "{out}");
}

#[test]
fn a_no_to_the_claude_question_runs_nothing_and_prints_the_command() {
    let d = TestDir::new("chan-no");
    let claude = fake_claude(&d, 0);
    let (out, r) = go(
        &opts(request(Some(McpScope::User), Some(claude))),
        &d,
        "\n\n\ny\nn\n",
    );
    r.unwrap();
    assert!(!d.join("args.txt").exists());
    assert!(out.contains("--scope user"), "{out}");
    assert!(out.contains("skipped"), "{out}");
}

#[test]
fn print_only_never_runs_claude_and_never_asks() {
    let d = TestDir::new("chan-print");
    let claude = fake_claude(&d, 0);
    let mut req = request(Some(McpScope::Local), Some(claude));
    req.print = true;
    let (out, r) = go(&opts(req), &d, "\n\n\ny\n");
    r.unwrap();
    assert!(!d.join("args.txt").exists());
    assert!(out.contains("--scope local"), "{out}");
}

#[test]
fn a_missing_claude_binary_only_prints() {
    let d = TestDir::new("chan-noclaude");
    let (out, r) = go(
        &opts(request(Some(McpScope::Project), None)),
        &d,
        "\n\n\ny\n",
    );
    r.unwrap();
    assert!(out.contains("claude mcp add"), "{out}");
    assert!(out.contains("not on PATH"), "{out}");
}

#[test]
fn a_failing_claude_is_reported_not_hidden() {
    let d = TestDir::new("chan-fail");
    let claude = fake_claude(&d, 3);
    let (_, r) = go(
        &opts(request(Some(McpScope::Project), Some(claude))),
        &d,
        "\n\n\ny\ny\n",
    );
    let err = format!("{:#}", r.unwrap_err());
    assert!(err.contains("claude mcp add"), "{err}");
}

#[test]
fn no_scope_on_a_terminal_asks_which() {
    let d = TestDir::new("chan-ask");
    let claude = fake_claude(&d, 0);
    // channel scope question first (user), then settings y, then run y
    let (_, r) = go(&opts(request(None, Some(claude))), &d, "\n\n\nuser\ny\ny\n");
    r.unwrap();
    let args = std::fs::read_to_string(d.join("args.txt")).unwrap();
    assert!(args.contains("user"), "{args}");
}

#[test]
fn no_scope_without_a_terminal_refuses_and_prints_every_command() {
    let d = TestDir::new("chan-refuse");
    let mut req = request(None, None);
    req.interactive = false;
    let (out, r) = go(&opts(req), &d, "");
    let err = format!("{:#}", r.unwrap_err());
    assert!(err.contains("--channel"), "{err}");
    for s in ["local", "project", "user"] {
        assert!(out.contains(&format!("--scope {s} ")), "{s}: {out}");
    }
    // nothing was written
    assert!(!d.join(".claude/settings.local.json").exists());
}

#[test]
fn an_invalid_name_is_refused_before_anything_is_written() {
    let d = TestDir::new("chan-badname");
    let mut req = request(Some(McpScope::Project), None);
    req.name = Some("bad name".into());
    let (_, r) = go(&opts(req), &d, "\n\n\ny\n");
    assert!(r.is_err());
    assert!(!d.join(".claude/settings.local.json").exists());
}

#[test]
fn the_env_merge_keeps_other_settings_and_other_env() {
    let d = TestDir::new("chan-merge");
    std::fs::create_dir_all(d.join(".claude")).unwrap();
    std::fs::write(
        d.join(".claude/settings.local.json"),
        r#"{"model":"x","env":{"A":"1","KLATCH_NAME":"old"}}"#,
    )
    .unwrap();
    let mut req = request(Some(McpScope::Project), None);
    req.print = true;
    let (_, r) = go(&opts(req), &d, "\n\n\ny\n");
    r.unwrap();
    let s = settings(&d);
    assert_eq!(s["model"], "x");
    assert_eq!(s["env"]["A"], "1");
    assert_eq!(s["env"]["KLATCH_NAME"], "seat-one");
    assert!(s["hooks"].is_object());
}

#[test]
fn the_inbox_wake_hook_is_left_alone_by_the_channel() {
    let d = TestDir::new("chan-wake");
    let mut o = opts({
        let mut r = request(Some(McpScope::Project), None);
        r.print = true;
        r
    });
    o.wake_inbox = Switch::On;
    let (_, r) = go(&o, &d, "\n\n\ny\n");
    r.unwrap();
    let s = settings(&d);
    assert!(
        s["hooks"]["SessionStart"]
            .to_string()
            .contains("--discover wake --inbox"),
        "{}",
        s["hooks"]["SessionStart"]
    );
}

// #3086: omp reads a project `.mcp.json`, so a project-scope entry gives its sessions the Claude Code member.
#[test]
fn a_project_scope_entry_says_omp_would_load_it_and_the_other_scopes_do_not() {
    for (scope, noted) in [
        (McpScope::Project, true),
        (McpScope::Local, false),
        (McpScope::User, false),
    ] {
        let dir = TestDir::new("chan-omp");
        let mut req = request(Some(scope), None);
        req.print = true;
        let (out, result) = go(&opts(req), &dir, "");
        result.unwrap();
        assert_eq!(out.contains("omp also loads .mcp.json"), noted, "{out}");
    }
}

#[test]
fn a_project_scope_note_comes_before_the_consent_question() {
    let dir = TestDir::new("chan-omp-ask");
    let claude = fake_claude(&dir, 0);
    let (out, result) = go(
        &opts(request(Some(McpScope::Project), Some(claude))),
        &dir,
        "\n\n\ny\nn\n",
    );
    result.unwrap();
    let note = out.find("omp also loads .mcp.json").expect(&out);
    let ask = out.find("Run it with the claude CLI?").expect(&out);
    assert!(note < ask, "{out}");
}

#[test]
fn a_missing_or_unrunnable_channel_server_is_refused_before_anything_is_written() {
    for (label, mode) in [("chan-nosrv", None), ("chan-noexec", Some(0o644))] {
        let d = TestDir::new(label);
        let bin = d.join("only-klatch");
        std::fs::create_dir_all(&bin).unwrap();
        let server = bin.join("klatch-server");
        if let Some(mode) = mode {
            std::fs::write(&server, "x").unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&server, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let claude = fake_claude(&d, 0);
        let o = opts(request(Some(McpScope::Local), Some(claude)));
        let (_, r) = go_as(&o, &d, &bin.join("klatch"), "\n\n\ny\ny\n");
        let e = r.unwrap_err().to_string();
        assert!(e.contains(&server.display().to_string()), "{e}");
        assert!(e.contains("install.sh"), "{e}");
        assert!(e.contains("nothing was written"), "{e}");
        assert!(!d.join(".claude").exists(), "{label}");
        assert!(!d.join("args.txt").exists(), "{label}");
    }
}

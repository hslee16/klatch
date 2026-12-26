//! #877: a room that requires a harness capability admits a genuine Claude Code session that has it, and nothing else.
//! The gateway learns the harness from evidence it checked itself: the session found above the process through the
//! harness registry and a live process whose program is `claude` (the same walk that names the member). A typed name,
//! a remembered session, a key bundle and Codex are not that evidence, so each of them is the generic floor.
//! Every test uses a home of its own and a registry of its own; none touches the real store or the real harness.
#![cfg(unix)]
mod common;

use common::*;
use klatch::keys::KeySource;
use klatch::store::SqliteStore;
use klatch::store::areas::*;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const REQUIRE: &str = "refuse:context-injection,pre-action-enforcement";

fn domain() -> &'static str {
    // this machine's own pid domain: `darwin`, or `linux::pid:[<namespace>]` on Linux (#171)
    klatch::harness::this_pid_domain()
}

fn lstart(pid: u32) -> String {
    let out = Command::new("ps")
        .env("TZ", "UTC")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Put the policy key the human's `klatch admin room-require` writes (admin needs a terminal, which a test has not).
fn require(h: &Home, room: &str, spec: &str) {
    assert!(h.run("seed", &["join", "seed-room"]).status.success());
    let key = klatch::keys::FileKeys::new(&h.0.join("keys"))
        .get(&klatch::keys::store_key_name(&h.0))
        .unwrap()
        .expect("the binary made a key");
    let store = SqliteStore::open(&h.0.join("rooms.db"), &key).unwrap();
    store
        .policy_set(&format!("room:{room}:require"), Some(spec), 1)
        .unwrap();
}

/// A program named `claude` (a symlink to the shell) running `script`, with a registry record for it under `fake`.
fn session(h: &Home, fake: &Path, script: &str, sid: &str) -> Child {
    let bin = h.0.join("claude");
    let _ = std::fs::remove_file(&bin);
    std::os::unix::fs::symlink("/bin/sh", &bin).unwrap();
    // The script waits for the record to be written, so klatch never looks before the registry has it.
    let ready = h.0.join(format!("ready-{sid}"));
    // a second session with the same id would find the first one's file and not wait (#3175)
    let _ = std::fs::remove_file(&ready);
    let script = format!(
        "n=0; while [ ! -f '{}' ]; do kill -0 $PPID && [ $n -lt 3000 ] || exit 98; sleep 0.02; n=$((n+1)); done; {script}",
        ready.display()
    );
    let child = Command::new(&bin)
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let dir = fake.join(".claude").join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let pid = child.id();
    for _ in 0..100 {
        if !lstart(pid).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let record = format!(
        r#"{{"pid":{pid},"sessionId":"{sid}","cwd":"/w","name":"claude-joiner","procStart":"{}","pidDomain":"{}"}}"#,
        lstart(pid),
        domain()
    );
    std::fs::write(dir.join(format!("{pid}.json")), record).unwrap();
    std::fs::write(ready, "").unwrap();
    child
}

/// The klatch command line as the shell script of a session runs it, with the environment a real session has: a
/// home of its own, no typed name unless `name` gives one.
fn klatch_in_session(h: &Home, fake: &Path, name: Option<&str>, args: &str) -> String {
    let name = name.map_or("-u KLATCH_NAME".to_string(), |n| format!("KLATCH_NAME={n}"));
    format!(
        "env -u KLATCH_IDENTITY_FILE {name} HOME='{}' KLATCH_HOME='{}' KLATCH_KEY_DIR='{}' '{}' {args}",
        fake.display(),
        h.0.display(),
        h.0.join("keys").display(),
        env!("CARGO_BIN_EXE_klatch")
    )
}

fn finish(child: Child) -> (bool, String) {
    let o = child.wait_with_output().unwrap();
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
    )
}

fn fake_home(h: &Home) -> PathBuf {
    let f = h.0.join("fake-home");
    std::fs::create_dir_all(&f).unwrap();
    f
}

#[test]
fn a_genuine_claude_code_session_joins_a_room_that_requires_what_it_has() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let fake = fake_home(&h);
    let s = session(
        &h,
        &fake,
        &klatch_in_session(&h, &fake, None, "--discover join gated"),
        "sess-gate-1",
    );
    let (ok, text) = finish(s);
    assert!(ok, "a real session was refused: {text}");
    assert!(text.contains("joined gated"), "{text}");
}

#[test]
fn a_typed_name_is_the_generic_floor_even_inside_a_real_session() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let fake = fake_home(&h);
    let s = session(
        &h,
        &fake,
        &klatch_in_session(&h, &fake, Some("typed"), "--discover join gated"),
        "sess-gate-2",
    );
    let (ok, text) = finish(s);
    assert!(!ok, "a typed name was admitted: {text}");
    assert!(
        text.contains("harness-capability") || text.contains("requires"),
        "{text}"
    );
    assert!(text.contains("generic"), "{text}");
}

#[test]
fn a_caller_with_no_session_above_it_is_the_generic_floor() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let err = h.fail("alice", &["join", "gated"]);
    assert!(err.contains("generic") && err.contains("requires"), "{err}");
}

#[test]
fn a_room_that_requires_nothing_still_admits_a_typed_name() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    assert!(h.run("alice", &["join", "open"]).status.success());
}

#[test]
fn a_hook_for_the_session_that_started_it_joins_and_a_hook_for_another_session_does_not() {
    let h = Home::new();
    require(&h, "lobby", REQUIRE);
    let fake = fake_home(&h);
    // SessionStart for the session the registry names: the lobby requires what Claude Code has, so it joins.
    let cmd = format!(
        "printf '%s' '{{\"session_id\":\"sess-hook-1\",\"hook_event_name\":\"SessionStart\"}}' | {}",
        klatch_in_session(&h, &fake, None, "--discover hook --event SessionStart")
    );
    let (ok, text) = finish(session(&h, &fake, &cmd, "sess-hook-1"));
    assert!(ok, "{text}");
    assert!(
        text.contains("joined lobby") || text.contains("back in lobby"),
        "{text}"
    );
    // The same registry record, but the hook was started for a different session id: that is the remembered path,
    // which is a typed-name grade of evidence, so it is the generic floor and the lobby refuses it.
    let cmd = format!(
        "printf '%s' '{{\"session_id\":\"sess-other\",\"hook_event_name\":\"SessionStart\"}}' | {}",
        klatch_in_session(&h, &fake, None, "--discover hook --event SessionStart")
    );
    let (_, text) = finish(session(&h, &fake, &cmd, "sess-hook-2"));
    assert!(!text.contains("joined lobby"), "{text}");
}

#[test]
fn a_wake_requirement_is_met_only_by_a_measured_version() {
    let h = Home::new();
    require(&h, "gated", "refuse:wake");
    let fake = fake_home(&h);
    // No `claude` on the PATH of the process, so the version probe cannot tell: wake is not satisfied.
    let cmd = klatch_in_session(&h, &fake, None, "--discover join gated");
    let cmd = format!("PATH=/usr/bin:/bin; export PATH; {cmd}");
    let (ok, text) = finish(session(&h, &fake, &cmd, "sess-wake-1"));
    assert!(!ok, "{text}");
    assert!(text.contains("wake"), "{text}");
}

#[test]
fn a_wake_requirement_is_met_by_a_claude_new_enough_to_have_it() {
    let h = Home::new();
    require(&h, "gated", "refuse:wake");
    let fake = fake_home(&h);
    let bin_dir = h.0.join("fakebin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let claude = bin_dir.join("claude");
    std::fs::write(
        &claude,
        "#!/bin/sh\nprintf '%s\\n' '2.1.325 (Claude Code)'\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cmd = klatch_in_session(&h, &fake, None, "--discover join gated");
    // The probe's limit is fixed far above what a loaded machine takes (the seam needs both variables), so the answer is
    // never raced against the production five seconds (#1866).
    let cmd = format!(
        "PATH='{}':/usr/bin:/bin; export PATH; KLATCH_TEST_SEAMS=1; KLATCH_TEST_PROBE_PATIENCE_MS=120000; \
         export KLATCH_TEST_SEAMS KLATCH_TEST_PROBE_PATIENCE_MS; {cmd}",
        bin_dir.display()
    );
    let (ok, text) = finish(session(&h, &fake, &cmd, "sess-wake-2"));
    assert!(ok, "{text}");
}

/// #1866: a `claude` that is there but slower than the probe's limit is refused (fail closed: wake is not measured) and the
/// refusal says it did not answer in time, not that wake is lacking for no reason. Forced with a slow child and a tiny
/// limit, so no load is needed.
#[test]
fn a_wake_requirement_is_refused_with_the_reason_when_claude_answers_too_late() {
    let h = Home::new();
    require(&h, "gated", "refuse:wake");
    let fake = fake_home(&h);
    let bin_dir = h.0.join("slowbin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let claude = bin_dir.join("claude");
    std::fs::write(
        &claude,
        "#!/bin/sh\nsleep 2\nprintf '%s\\n' '2.1.325 (Claude Code)'\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cmd = klatch_in_session(&h, &fake, None, "--discover join gated");
    let cmd = format!(
        "PATH='{}':/usr/bin:/bin; export PATH; KLATCH_TEST_SEAMS=1; KLATCH_TEST_PROBE_PATIENCE_MS=100; \
         export KLATCH_TEST_SEAMS KLATCH_TEST_PROBE_PATIENCE_MS; {cmd}",
        bin_dir.display()
    );
    let (ok, text) = finish(session(&h, &fake, &cmd, "sess-wake-3"));
    assert!(!ok, "{text}");
    assert!(text.contains("did not answer within 100 ms"), "{text}");
}

/// Owner decision 2026-12-05 (#1866, #1878): a `claude` that is slow on its first run only (longer than the probe's 5
/// second limit) is asked once more, and the join that needs wake passes. Total probe time is two limits and a pause.
#[test]
fn a_wake_requirement_is_met_by_a_claude_that_is_slow_once() {
    let h = Home::new();
    require(&h, "gated", "refuse:wake");
    let fake = fake_home(&h);
    let bin_dir = h.0.join("slowoncebin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let marker = h.0.join("slow-once-marker");
    let claude = bin_dir.join("claude");
    std::fs::write(
        &claude,
        format!(
            "#!/bin/sh\nif [ ! -e '{m}' ]; then : > '{m}'; sleep 20; fi\nprintf '%s\\n' '2.1.325 (Claude Code)'\n",
            m = marker.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cmd = klatch_in_session(&h, &fake, None, "--discover join gated");
    let cmd = format!(
        "PATH='{}':/usr/bin:/bin; export PATH; KLATCH_TEST_SEAMS=1; KLATCH_TEST_PROBE_PATIENCE_MS=5000; \
         export KLATCH_TEST_SEAMS KLATCH_TEST_PROBE_PATIENCE_MS; {cmd}",
        bin_dir.display()
    );
    let (ok, text) = finish(session(&h, &fake, &cmd, "sess-wake-4"));
    assert!(ok, "{text}");
}

/// `klatch serve --stdio` in a session, fed one `join gated` request on standard input.
fn serve_join(h: &Home, fake: &Path, name: Option<&str>, sid: &str) -> (bool, String) {
    let frame = request("j", "join", r#"{"room":"gated"}"#);
    let serve = klatch_in_session(h, fake, name, "--discover serve --stdio");
    let cmd = format!("printf '%s\\n' '{frame}' | {serve}");
    finish(session(h, fake, &cmd, sid))
}

#[test]
fn serve_stdio_in_a_genuine_claude_code_session_joins_a_room_that_requires_what_it_has() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let fake = fake_home(&h);
    let (_, text) = serve_join(&h, &fake, None, "sess-serve-1");
    assert!(text.contains(r#""ok":true"#), "{text}");
    assert!(!text.contains("generic"), "{text}");
}

#[test]
fn serve_stdio_with_a_typed_name_is_the_generic_floor_even_inside_a_real_session() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let fake = fake_home(&h);
    let (_, text) = serve_join(&h, &fake, Some("typed"), "sess-serve-2");
    assert!(
        !text.contains(r#""ok":true"#),
        "a typed name was admitted: {text}"
    );
    assert!(text.contains("generic"), "{text}");
}

/// `klatch mcp --stdio` in a session, fed `initialize` and one `klatch_join` tool call on standard input.
fn mcp_join(h: &Home, fake: &Path, name: Option<&str>, sid: &str) -> (bool, String) {
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;
    let call = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"klatch_join","arguments":{"room":"gated"}}}"#;
    let mcp = klatch_in_session(h, fake, name, "--discover mcp --stdio");
    let cmd = format!("printf '%s\\n%s\\n' '{init}' '{call}' | {mcp}");
    finish(session(h, fake, &cmd, sid))
}

#[test]
fn mcp_stdio_in_a_genuine_claude_code_session_joins_a_room_that_requires_what_it_has() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let fake = fake_home(&h);
    let (_, text) = mcp_join(&h, &fake, None, "sess-mcp-1");
    assert!(text.contains(r#""id":2"#), "{text}");
    assert!(!text.contains(r#""isError":true"#), "{text}");
    assert!(!text.contains("generic"), "{text}");
}

#[test]
fn mcp_stdio_with_a_typed_name_is_the_generic_floor_even_inside_a_real_session() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let fake = fake_home(&h);
    let (_, text) = mcp_join(&h, &fake, Some("typed"), "sess-mcp-2");
    assert!(text.contains(r#""isError":true"#), "{text}");
    assert!(text.contains("generic"), "{text}");
}

#[test]
fn serve_stdio_with_no_session_above_it_is_the_generic_floor() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let frame = request("j", "join", r#"{"room":"gated"}"#);
    let frames = h.serve("alice", &[&frame]);
    let text = format!("{frames:?}");
    assert!(text.contains("generic"), "{text}");
}

/// Make `gated` a room with one message, then require `REQUIRE` of it.
fn busy_gated_room(h: &Home) {
    assert!(h.run("seed", &["post", "gated", "one"]).status.success());
    require(h, "gated", REQUIRE);
}

/// #2427: `join` is refused, and no other command puts the same caller in the room instead.
#[test]
fn a_caller_refused_at_join_cannot_post_or_read_its_way_into_the_room() {
    let h = Home::new();
    busy_gated_room(&h);
    h.fail("alice", &["join", "gated"]);
    for args in [
        &["post", "gated", "hi"][..],
        &["read", "gated"],
        &["wait", "gated", "--timeout", "1"],
        &["status", "gated", "here"],
        &["mute", "gated"],
    ] {
        let err = h.fail("alice", args);
        assert!(err.contains("klatch join gated"), "{args:?}: {err}");
    }
    let who = h.run("seed", &["who", "gated"]);
    let who = String::from_utf8_lossy(&who.stdout);
    assert!(who.contains("seed") && !who.contains("alice"), "{who}");
}

/// #2427: a post is not judged by the harness itself, so a session that has the capability joins first.
#[test]
fn a_genuine_session_posts_in_a_gated_room_after_it_joined() {
    let h = Home::new();
    busy_gated_room(&h);
    let fake = fake_home(&h);
    let post = klatch_in_session(&h, &fake, None, "--discover post gated hi");
    let (ok, text) = finish(session(&h, &fake, &post, "sess-post-1"));
    assert!(!ok && text.contains("klatch join gated"), "{text}");
    let join = klatch_in_session(&h, &fake, None, "--discover join gated");
    let cmd = format!("{join} && {post}");
    let (ok, text) = finish(session(&h, &fake, &cmd, "sess-post-1"));
    assert!(ok, "{text}");
}

const LOBBY_REFUSED: &str = "klatch: lobby refused the join";

/// What a SessionStart hook for the typed name `alice` prints.
fn start_of_alice(h: &Home) -> String {
    h.ok("alice", &["hook", "--event", "SessionStart"])
}

/// `alice` is in room `r` with an unread message there.
fn alice_has_mail(h: &Home) {
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["post", "r", "mail-for-alice"]);
}

/// #2453: a lobby that refuses the join does not take the rest of the session start with it.
#[test]
fn a_session_start_the_lobby_refuses_still_digests_the_other_rooms_and_says_so_in_one_line() {
    let h = Home::new();
    require(&h, "lobby", REQUIRE);
    alice_has_mail(&h);
    let out = start_of_alice(&h);
    assert_lacks(&out, &["could not read the rooms", "joined lobby"]);
    assert_has(&out, &[LOBBY_REFUSED, "r 1 new"]);
    assert_eq!(out.matches(LOBBY_REFUSED).count(), 1, "{out}");
    let who = h.ok("seed", &["who", "lobby"]);
    assert!(!who.contains("alice"), "{who}");
}

/// #2453: the same when the stored requirement cannot be read, which refuses every joiner.
#[test]
fn a_session_start_under_a_requirement_this_build_cannot_read_goes_on() {
    let h = Home::new();
    require(&h, "lobby", "refuse:no-such-capability");
    alice_has_mail(&h);
    let out = start_of_alice(&h);
    assert_lacks(&out, &["could not read the rooms"]);
    assert_has(&out, &[LOBBY_REFUSED, "r 1 new"]);
}

/// #2453: a member seated before the requirement keeps its place, and still gets what is new there.
#[test]
fn a_session_start_of_a_member_seated_before_the_requirement_keeps_its_lobby_mail() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["post", "lobby", "lobby-mail"]);
    require(&h, "lobby", REQUIRE);
    let out = start_of_alice(&h);
    assert_lacks(&out, &["could not read the rooms", "not joined"]);
    assert_has(&out, &[LOBBY_REFUSED, "1 new in lobby", CONVENTION]);
}

/// #2453: a start that is admitted says nothing about a refusal.
#[test]
fn a_session_start_the_lobby_admits_says_nothing_about_a_refusal() {
    let h = Home::new();
    require(&h, "gated", REQUIRE);
    let out = start_of_alice(&h);
    assert_lacks(&out, &[LOBBY_REFUSED]);
    assert_has(&out, &["joined lobby as alice"]);
}

const CONVENTION: &str = "[klatch convention";

/// #2457: a start that is not in the lobby is not taught to post, wait or claim there.
#[test]
fn a_session_start_the_lobby_refuses_teaches_no_lobby_convention() {
    let h = Home::new();
    require(&h, "lobby", REQUIRE);
    alice_has_mail(&h);
    let out = start_of_alice(&h);
    assert_has(&out, &[LOBBY_REFUSED, "r 1 new"]);
    assert_lacks(
        &out,
        &[CONVENTION, "You share the room", "post lobby", "wait lobby"],
    );
}

/// #2457: `--board` still shows its room to such a start, and still without the lobby convention.
#[test]
fn a_session_start_the_lobby_refuses_keeps_the_board_it_was_asked_to_show() {
    let h = Home::new();
    require(&h, "lobby", REQUIRE);
    h.ok(
        "bob",
        &["post", "side", "seeking: decision: side-board-ask"],
    );
    let out = h.ok(
        "alice",
        &["hook", "--event", "SessionStart", "--board", "side"],
    );
    assert_has(&out, &[LOBBY_REFUSED, "side-board-ask"]);
    assert_lacks(&out, &[CONVENTION]);
}

/// #2457: a seated member with nothing new in the lobby is still in it, so it is still taught.
#[test]
fn a_seated_member_with_no_lobby_mail_is_still_taught_the_convention() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    require(&h, "lobby", REQUIRE);
    let out = start_of_alice(&h);
    assert_has(&out, &[LOBBY_REFUSED, CONVENTION]);
}

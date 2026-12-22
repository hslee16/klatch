//! End-to-end tests: run the real binary against a throwaway KLATCH_HOME.
mod common;

use common::*;

#[test]
fn init_project_yes_writes_the_hooks_with_the_absolute_binary_path_and_nothing_else() {
    let s = Setup::new();
    let o = s.init(&["--scope", "project", "--yes"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = Setup::read(&s.project_settings());
    let bin = env!("CARGO_BIN_EXE_klatch");
    for e in ["SessionStart", "UserPromptSubmit", "PostToolUse"] {
        let c = hook_cmds(&v, e);
        assert_eq!(c.len(), 1, "{e}");
        assert!(
            c[0].contains(bin) && c[0].contains("--discover hook --event"),
            "{}",
            c[0]
        );
        assert!(!c[0].contains('$'), "a shell variable in {}", c[0]);
    }
    assert!(!hook_cmds(&v, "SessionStart")[0].contains("--board"));
    assert!(
        !s.user_settings().exists(),
        "user scope written without being asked"
    );
}

#[test]
fn init_is_safe_to_run_again() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    let before = std::fs::read(s.project_settings()).unwrap();
    let o = s.init(&["--scope", "project", "--yes"], "");
    assert!(out(&o).contains("already up to date"), "got: {}", out(&o));
    assert_eq!(std::fs::read(s.project_settings()).unwrap(), before);
}

#[test]
fn init_user_and_both_write_the_scopes_asked_for() {
    let s = Setup::new();
    s.init(&["--scope", "user", "--yes"], "");
    assert!(s.user_settings().exists() && !s.project_settings().exists());
    let b = Setup::new();
    b.init(&["--scope", "both", "--yes"], "");
    assert!(b.user_settings().exists() && b.project_settings().exists());
}

#[test]
fn init_yes_without_a_scope_refuses_and_writes_nothing() {
    let s = Setup::new();
    let o = s.init(&["--yes"], "");
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("--scope"));
    assert!(!s.project_settings().exists() && !s.user_settings().exists());
}

#[test]
fn init_asks_before_writing_shows_the_diff_and_a_no_writes_nothing() {
    let s = Setup::new();
    let o = s.init(&["--scope", "project"], "n\ny\ny\nn\n");
    assert!(o.status.success());
    assert!(
        out(&o).contains("+ ") && out(&o).contains("--discover hook --event"),
        "no diff: {}",
        out(&o)
    );
    assert!(!s.project_settings().exists(), "wrote without a yes");
    let y = s.init(&["--scope", "project"], "n\ny\ny\ny\n");
    assert!(y.status.success());
    assert!(s.project_settings().exists());
}

#[test]
fn init_both_consents_to_each_scope_separately() {
    let s = Setup::new();
    s.init(&["--scope", "both"], "n\ny\ny\ny\nn\n");
    assert!(s.project_settings().exists(), "project was said yes");
    assert!(!s.user_settings().exists(), "user was said no");
}

#[test]
fn the_board_is_off_unless_asked_for_and_only_on_session_start() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    assert!(!hook_cmds(&Setup::read(&s.project_settings()), "SessionStart")[0].contains("--board"));
    let b = Setup::new();
    b.init(&["--scope", "project", "--yes", "--board", "lobby"], "");
    let v = Setup::read(&b.project_settings());
    assert!(hook_cmds(&v, "SessionStart")[0].ends_with("--board lobby"));
    assert!(!hook_cmds(&v, "PostToolUse")[0].contains("--board"));
    let i = Setup::new();
    i.init(&["--scope", "project"], "y\ny\ny\ny\n");
    assert!(
        hook_cmds(&Setup::read(&i.project_settings()), "SessionStart")[0].contains("--board lobby")
    );
}

#[test]
fn init_keeps_existing_settings_and_their_order() {
    let s = Setup::new();
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    std::fs::write(
        s.project_settings(),
        r#"{"zeta":1,"permissions":{"allow":["Bash(ls)"]},"hooks":{"PostToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"/usr/bin/audit"}]}]}}"#,
    )
    .unwrap();
    s.init(&["--scope", "project", "--yes"], "");
    let text = std::fs::read_to_string(s.project_settings()).unwrap();
    assert!(
        text.find("zeta").unwrap() < text.find("permissions").unwrap(),
        "keys were reordered"
    );
    let v = Setup::read(&s.project_settings());
    assert_eq!(v["permissions"]["allow"][0], "Bash(ls)");
    assert!(hook_cmds(&v, "PostToolUse").contains(&"/usr/bin/audit".to_string()));
}

#[test]
fn init_refuses_an_unreadable_settings_file_and_writes_no_scope_at_all() {
    let s = Setup::new();
    std::fs::create_dir_all(s.home().join(".claude")).unwrap();
    std::fs::write(s.user_settings(), "{ not json").unwrap();
    let o = s.init(&["--scope", "both", "--yes"], "");
    assert!(!o.status.success());
    assert_eq!(
        std::fs::read_to_string(s.user_settings()).unwrap(),
        "{ not json"
    );
    assert!(
        !s.project_settings().exists(),
        "wrote one scope although the other was unreadable"
    );
}

#[test]
fn hooks_shows_when_each_event_last_ran_with_a_count_and_no_content() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["post", "r", "secret-looking message body"]);
    assert!(
        h.ok("alice", &["hooks"]).contains("no hook has run"),
        "before any run"
    );
    h.ok("alice", &["hook", "--event", "SessionStart"]);
    h.ok("alice", &["hook", "--event", "PostToolUse"]);
    h.ok("alice", &["hook", "--event", "PostToolUse"]);
    let own = h.ok("alice", &["hooks"]);
    assert!(
        own.contains("SessionStart") && own.contains("runs 1"),
        "got: {own}"
    );
    assert!(
        own.contains("PostToolUse") && own.contains("runs 2"),
        "got: {own}"
    );
    assert!(
        !own.contains("secret-looking"),
        "message content leaked: {own}"
    );
    let other = h.ok("bob", &["hooks", "--of", "alice"]);
    assert!(
        other.contains("PostToolUse") && other.contains("runs 2"),
        "got: {other}"
    );
}

#[test]
fn the_claim_and_wake_hooks_are_off_unless_asked_for() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    let v = Setup::read(&s.project_settings());
    assert!(v["hooks"].get("PreToolUse").is_none());
    assert_eq!(v["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
}

#[test]
fn enforce_and_wake_install_remove_and_survive_a_plain_rerun() {
    let s = Setup::new();
    let ok = |args: &[&str]| {
        let o = s.init(args, "");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    ok(&[
        "--scope",
        "project",
        "--yes",
        "--no-machine-status",
        "--enforce",
        "--wake-inbox",
    ]);
    let v = Setup::read(&s.project_settings());
    assert_eq!(hook_cmds(&v, "PreToolUse").len(), 1);
    assert!(
        hook_cmds(&v, "SessionStart")
            .iter()
            .any(|c| c.contains(" wake "))
    );
    // a plain rerun keeps both
    ok(&["--scope", "project", "--yes", "--no-machine-status"]);
    assert_eq!(Setup::read(&s.project_settings()), v);
    // each goes away on its own flag, the rest stays
    ok(&[
        "--scope",
        "project",
        "--yes",
        "--no-machine-status",
        "--no-enforce",
    ]);
    let v = Setup::read(&s.project_settings());
    assert!(v["hooks"].get("PreToolUse").is_none());
    assert!(
        hook_cmds(&v, "SessionStart")
            .iter()
            .any(|c| c.contains(" wake "))
    );
    ok(&["--scope", "project", "--yes", "--no-wake-inbox"]);
    let v = Setup::read(&s.project_settings());
    assert_eq!(v["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
    assert!(v["hooks"].get("Stop").is_none());
}

#[test]
fn a_flag_and_its_opposite_are_refused() {
    let s = Setup::new();
    assert!(
        !s.init(
            &["--scope", "project", "--yes", "--enforce", "--no-enforce"],
            ""
        )
        .status
        .success()
    );
    assert!(
        !s.init(&["--scope", "project", "--yes", "--wake", "--no-wake"], "")
            .status
            .success()
    );
}

// ---- init --uninstall (#436): remove klatch's hooks, and only klatch's ----

const OTHERS: &str = r#"{"zeta":1,"permissions":{"allow":["Bash(ls)"]},"hooks":{
  "PostToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"/usr/bin/audit"}]}],
  "Stop":[{"hooks":[{"type":"command","command":"/usr/local/bin/notify-done"}]}]}}"#;

fn commands_anywhere(v: &serde_json::Value) -> Vec<String> {
    let lists = v["hooks"].as_object().into_iter().flat_map(|h| h.values());
    let groups = lists.flat_map(|list| list.as_array().into_iter().flatten());
    let hooks = groups.flat_map(|m| m["hooks"].as_array().into_iter().flatten());
    hooks
        .filter_map(|h| h["command"].as_str())
        .map(str::to_string)
        .collect()
}

fn install_everything(s: &Setup) {
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    std::fs::write(s.project_settings(), OTHERS).unwrap();
    let o = s.init(
        &["--scope", "project", "--yes", "--enforce", "--wake-inbox"],
        "",
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let before = commands_anywhere(&Setup::read(&s.project_settings()));
    assert!(
        before.iter().filter(|c| c.contains("klatch")).count() >= 6,
        "the fixture should hold every klatch hook: {before:?}"
    );
}

#[test]
fn uninstall_removes_every_klatch_hook_and_keeps_everything_else() {
    let s = Setup::new();
    install_everything(&s);
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = Setup::read(&s.project_settings());
    let left = commands_anywhere(&v);
    assert!(
        !left.iter().any(|c| c.contains("klatch")),
        "klatch hooks remain: {left:?}"
    );
    assert!(left.contains(&"/usr/bin/audit".to_string()), "{left:?}");
    assert!(
        left.contains(&"/usr/local/bin/notify-done".to_string()),
        "{left:?}"
    );
    assert_eq!(v["permissions"]["allow"][0], "Bash(ls)");
    assert_eq!(v["zeta"], 1);
    // an event klatch alone used leaves no empty list behind
    for e in [
        "SessionStart",
        "UserPromptSubmit",
        "SessionEnd",
        "PreToolUse",
    ] {
        assert!(v["hooks"].get(e).is_none(), "an empty {e} list was left");
    }
    let text = std::fs::read_to_string(s.project_settings()).unwrap();
    assert!(
        text.find("zeta").unwrap() < text.find("permissions").unwrap(),
        "keys were reordered"
    );
}

#[test]
fn uninstall_says_the_rooms_and_the_key_are_kept() {
    let s = Setup::new();
    install_everything(&s);
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    let text = out(&o);
    assert!(
        text.contains("not touched") && text.contains("UNINSTALL.md"),
        "no note about the data: {text}"
    );
}

#[test]
fn uninstall_with_nothing_installed_changes_nothing() {
    let s = Setup::new();
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    std::fs::write(s.project_settings(), OTHERS).unwrap();
    let before = std::fs::read(s.project_settings()).unwrap();
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(o.status.success());
    assert!(out(&o).contains("nothing to remove"), "{}", out(&o));
    assert_eq!(std::fs::read(s.project_settings()).unwrap(), before);
}

#[test]
fn uninstall_without_a_settings_file_creates_nothing() {
    let s = Setup::new();
    let o = s.init(&["--uninstall", "--scope", "both", "--yes"], "");
    assert!(o.status.success());
    assert!(out(&o).contains("nothing to remove"), "{}", out(&o));
    assert!(!s.project_settings().exists() && !s.user_settings().exists());
}

#[test]
fn uninstall_is_safe_to_run_twice() {
    let s = Setup::new();
    install_everything(&s);
    s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    let after_first = std::fs::read(s.project_settings()).unwrap();
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(out(&o).contains("nothing to remove"), "{}", out(&o));
    assert_eq!(std::fs::read(s.project_settings()).unwrap(), after_first);
}

#[test]
fn uninstall_shows_the_diff_and_a_no_keeps_the_file() {
    let s = Setup::new();
    install_everything(&s);
    let before = std::fs::read(s.project_settings()).unwrap();
    let o = s.init(&["--uninstall", "--scope", "project"], "n\n");
    assert!(o.status.success());
    assert!(out(&o).contains("- "), "no diff shown: {}", out(&o));
    assert_eq!(
        std::fs::read(s.project_settings()).unwrap(),
        before,
        "wrote without a yes"
    );
    let y = s.init(&["--uninstall", "--scope", "project"], "y\n");
    assert!(y.status.success());
    let left = commands_anywhere(&Setup::read(&s.project_settings()));
    assert!(!left.iter().any(|c| c.contains("klatch")), "{left:?}");
}

#[test]
fn uninstall_only_removes_what_klatch_wrote() {
    let s = Setup::new();
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    std::fs::write(
        s.project_settings(),
        r#"{"hooks":{"PostToolUse":[{"hooks":[
          {"type":"command","command":"echo klatch is mentioned here"},
          {"type":"command","command":"/usr/bin/klatch-backup --nightly"}]}]}}"#,
    )
    .unwrap();
    let before = std::fs::read(s.project_settings()).unwrap();
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(o.status.success());
    assert_eq!(
        std::fs::read(s.project_settings()).unwrap(),
        before,
        "a hook that only mentions klatch was removed"
    );
}

#[test]
fn uninstall_refuses_an_unreadable_settings_file_and_touches_no_scope() {
    let s = Setup::new();
    install_everything(&s);
    let project_before = std::fs::read(s.project_settings()).unwrap();
    std::fs::create_dir_all(s.home().join(".claude")).unwrap();
    std::fs::write(s.user_settings(), "{ not json").unwrap();
    let o = s.init(&["--uninstall", "--scope", "both", "--yes"], "");
    assert!(!o.status.success());
    assert_eq!(
        std::fs::read_to_string(s.user_settings()).unwrap(),
        "{ not json"
    );
    assert_eq!(std::fs::read(s.project_settings()).unwrap(), project_before);
}

#[test]
fn uninstall_cleans_both_scopes() {
    let s = Setup::new();
    s.init(&["--scope", "both", "--yes"], "");
    assert!(s.user_settings().exists() && s.project_settings().exists());
    let o = s.init(&["--uninstall", "--scope", "both", "--yes"], "");
    assert!(o.status.success());
    // init made both files and they hold nothing else, so uninstall leaves no file behind (#2147)
    assert!(!s.user_settings().exists() && !s.project_settings().exists());
}

// ---- uninstall and the files init created (#2147) ----

#[test]
fn uninstall_deletes_a_settings_file_that_holds_nothing_but_klatchs_hooks() {
    let s = Setup::new();
    s.init(
        &["--scope", "both", "--yes", "--enforce", "--wake-inbox"],
        "",
    );
    let o = s.init(&["--uninstall", "--scope", "both", "--yes"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(
        !s.user_settings().exists(),
        "an empty {{}} user file was left"
    );
    assert!(
        !s.project_settings().exists(),
        "an empty {{}} project file was left"
    );
    assert!(
        out(&o).contains("deleted"),
        "the deletion is not said: {}",
        out(&o)
    );
}

#[test]
fn uninstall_keeps_an_existing_file_init_only_added_to() {
    let s = Setup::new();
    install_everything(&s);
    s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    let v = Setup::read(&s.project_settings());
    assert_eq!(v["zeta"], 1);
    assert!(commands_anywhere(&v).contains(&"/usr/bin/audit".to_string()));
}

#[test]
fn uninstall_keeps_a_file_the_user_edited_after_init() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    let mut v = Setup::read(&s.project_settings());
    v["theme"] = serde_json::json!("dark");
    std::fs::write(s.project_settings(), v.to_string()).unwrap();
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(o.status.success());
    assert_eq!(
        Setup::read(&s.project_settings()),
        serde_json::json!({"theme": "dark"})
    );
}

#[test]
fn uninstall_never_touches_an_empty_object_file_that_holds_no_klatch_hook() {
    let s = Setup::new();
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    std::fs::write(s.project_settings(), "{}\n").unwrap();
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(o.status.success());
    assert!(out(&o).contains("nothing to remove"), "{}", out(&o));
    assert_eq!(
        std::fs::read_to_string(s.project_settings()).unwrap(),
        "{}\n"
    );
}

#[test]
fn uninstall_deletes_a_file_that_was_an_empty_object_before_init_since_it_says_the_same() {
    // init does not record which files it created, so a file that was exactly `{}` before init cannot be told from
    // one init made. Both end as `{}` with no other key, which carries nothing, so both are deleted.
    let s = Setup::new();
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    std::fs::write(s.project_settings(), "{}\n").unwrap();
    s.init(&["--scope", "project", "--yes"], "");
    assert!(!commands_anywhere(&Setup::read(&s.project_settings())).is_empty());
    s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(!s.project_settings().exists());
}

#[test]
fn a_no_to_the_uninstall_keeps_the_file_even_when_it_would_be_empty() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    let before = std::fs::read(s.project_settings()).unwrap();
    let o = s.init(&["--uninstall", "--scope", "project"], "n\n");
    assert!(o.status.success());
    assert_eq!(std::fs::read(s.project_settings()).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn uninstall_leaves_a_symlinked_settings_file_in_place_as_an_empty_object() {
    let s = Setup::new();
    let target = s.home().join("dotfiles-settings.json");
    std::fs::write(&target, "{}\n").unwrap();
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    std::os::unix::fs::symlink(&target, s.project_settings()).unwrap();
    s.init(&["--scope", "project", "--yes"], "");
    s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(
        std::fs::symlink_metadata(s.project_settings())
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link was removed"
    );
    assert_eq!(Setup::read(&target), serde_json::json!({}));
}

#[test]
fn uninstall_and_init_again_gives_back_the_same_hooks() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    let installed = std::fs::read(s.project_settings()).unwrap();
    s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    s.init(&["--scope", "project", "--yes"], "");
    assert_eq!(std::fs::read(s.project_settings()).unwrap(), installed);
}

#[test]
fn uninstall_does_not_combine_with_options_that_install() {
    let s = Setup::new();
    for flag in [&["--enforce"][..], &["--wake"], &["--board", "lobby"]] {
        let mut args = vec!["--uninstall", "--scope", "project", "--yes"];
        args.extend_from_slice(flag);
        let o = s.init(&args, "");
        assert!(!o.status.success(), "accepted --uninstall with {flag:?}");
    }
    assert!(!s.project_settings().exists());
}

#[test]
fn init_ends_with_where_the_data_lives_and_the_doctor_step_and_writes_nothing_for_them() {
    let s = Setup::new();
    let o = s.init(&["--scope", "project", "--yes"], "");
    let said = out(&o);
    let data = s.home().join(".klatch");
    assert!(said.contains(&data.display().to_string()), "{said}");
    assert!(said.contains("KLATCH_HOME"), "{said}");
    assert!(said.contains("klatch doctor"), "{said}");
    assert!(!data.exists(), "init created the data directory");
    let again = s.init(&["--scope", "project", "--yes"], "");
    assert!(
        out(&again).contains("klatch doctor"),
        "not said on a re-run: {}",
        out(&again)
    );
}

#[test]
fn uninstall_does_not_print_the_next_steps() {
    let s = Setup::new();
    s.init(&["--scope", "project", "--yes"], "");
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(!out(&o).contains("klatch doctor"), "{}", out(&o));
}

// ---- the diff never prints settings outside hooks (#2358) ----

fn secret() -> String {
    ["Zq8", "rT2!"].concat()
}

fn settings_with_env(s: &Setup) {
    let p = s.project_settings();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let v = serde_json::json!({"env": {"SOME_API_TOKEN": secret()}, "model": "x"});
    std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
}

#[test]
fn the_init_diff_hides_an_env_secret_and_still_shows_the_hooks() {
    let s = Setup::new();
    settings_with_env(&s);
    let o = s.init(&["--scope", "project", "--yes"], "");
    let text = out(&o);
    assert!(
        !text.contains(&secret()),
        "the diff echoed a settings value"
    );
    assert!(
        !text.contains("SOME_API_TOKEN"),
        "an unchanged env key was printed"
    );
    assert!(
        text.contains("+ ") && text.contains("SessionStart"),
        "{text}"
    );
}

#[test]
fn the_consent_and_uninstall_diffs_hide_an_env_secret() {
    let s = Setup::new();
    settings_with_env(&s);
    s.init(&["--scope", "project", "--yes"], "");
    let o = s.klatch(
        "consent",
        &["join", "off", "--scope", "project", "--yes"],
        "",
    );
    assert!(
        !out(&o).contains(&secret()),
        "consent echoed a settings value"
    );
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    let text = out(&o);
    assert!(
        !text.contains(&secret()),
        "uninstall echoed a settings value"
    );
    assert!(
        text.contains("- ") && text.contains("SessionStart"),
        "{text}"
    );
}

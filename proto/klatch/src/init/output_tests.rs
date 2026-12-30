//! What `init` prints for a person to check (#3481, #3480, #3482).

use super::*;
use serde_json::json;

fn text(v: &serde_json::Value) -> String {
    serde_json::to_string_pretty(v).unwrap()
}

fn hooks(entry: serde_json::Value) -> serde_json::Value {
    json!({"hooks": {"SessionStart": [{"hooks": [entry]}]}})
}

#[test]
fn a_command_that_only_gains_a_line_after_it_is_not_shown_as_changed() {
    let old = hooks(json!({"type": "command", "command": "/k hook"}));
    let new = hooks(json!({"type": "command", "command": "/k hook", "timeout": 30}));
    let out = settings_diff(&text(&old), &text(&new));
    assert!(out.contains("+             \"timeout\": 30"), "{out}");
    assert!(!out.contains("- "), "{out}");
    assert!(!out.contains("+             \"command\""), "{out}");
}

#[test]
fn the_name_klatch_writes_is_shown_and_every_other_value_stays_hidden() {
    let old = json!({});
    let new = json!({"env": {"KLATCH_NAME": "shop", "TOKEN": "s3cret"}});
    let out = settings_diff(&text(&old), &text(&new));
    assert!(out.contains("\"KLATCH_NAME\": \"shop\""), "{out}");
    assert!(out.contains("\"env\": {"), "{out}");
    assert!(!out.contains("s3cret"), "{out}");
    assert!(out.contains("\"TOKEN\": (value hidden)"), "{out}");
}

#[test]
fn a_name_that_is_taken_out_stays_hidden() {
    let old = json!({"env": {"KLATCH_NAME": "mine"}});
    let new = json!({"env": {"KLATCH_NAME": "shop"}});
    let out = settings_diff(&text(&old), &text(&new));
    assert!(!out.contains("mine") && out.contains("shop"), "{out}");
}

#[test]
fn colour_marks_added_and_removed_lines_only() {
    let painted = paint_diff("+ a\n- b\n  c\n", true);
    assert_eq!(painted, "\x1b[32m+ a\x1b[0m\n\x1b[31m- b\x1b[0m\n  c\n");
    assert_eq!(paint_diff("+ a\n- b\n", false), "+ a\n- b\n");
}

#[test]
fn without_the_inbox_wake_the_launch_text_promises_no_wake() {
    let off = channel::launch_text(false);
    assert!(off.contains("is not woken"), "{off}");
    assert!(off.contains("klatch init --wake-inbox"), "{off}");
    let on = channel::launch_text(true);
    assert!(on.contains("still woken by the inbox wake"), "{on}");
    assert!(!on.contains("--wake-inbox"), "{on}");
}

#[test]
fn the_command_to_run_next_ends_the_launch_text() {
    for inbox in [true, false] {
        let t = channel::launch_text(inbox);
        assert!(
            t.ends_with(
                "  DO_NOT_TRACK=0 claude --dangerously-load-development-channels server:klatch\n"
            ),
            "{t}"
        );
    }
}

/// The questions, with every answer left empty.
fn asked() -> String {
    let mut input: &[u8] = b"";
    let mut out = Vec::new();
    let mut io = Io {
        input: &mut input,
        out: &mut out,
        fancy: false,
    };
    let options = Options {
        scope: None,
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
        channel: None,
    };
    io.choose(&options).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn each_question_is_short_and_says_what_it_means() {
    let out = asked();
    for line in out.lines() {
        assert!(line.len() <= 100, "too long: {line}");
    }
    assert!(
        out.contains("Where should klatch install its hooks?"),
        "{out}"
    );
    assert!(out.contains("project, user or both [project]: "), "{out}");
    assert!(
        out.contains("The lobby is the room every session shares."),
        "{out}"
    );
    assert!(out.contains("[y/N]") && out.contains("[Y/n]"), "{out}");
}

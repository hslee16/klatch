//! Tests for the small identity helpers a Linux mutation run of the module found unpinned (#2293). None of them
//! depends on the environment of the run: an agent session sets `KLATCH_NAME` and the Codex ids for its own use.

use super::*;

#[test]
fn a_session_id_is_plain_letters_digits_dashes_and_underscores_up_to_128() {
    for ok in ["a", "0199-ab_CD", &"x".repeat(128)] {
        assert_eq!(plain_id(ok), Some(ok));
    }
    for bad in ["", "a b", "a/b", "a.b", "é", &"x".repeat(129)] {
        assert_eq!(plain_id(bad), None, "{bad:?}");
    }
}

#[test]
fn a_codex_member_is_named_for_its_directory_as_a_valid_name() {
    assert_eq!(codex_member_base(Some("/w/my.app_2")), "codex-my.app_2");
    assert_eq!(codex_member_base(Some("/w/a b&c")), "codex-a-b-c");
    assert_eq!(codex_member_base(Some("/w/(x)")), "codex-x");
    assert_eq!(codex_member_base(Some("/")), "codex");
    assert_eq!(codex_member_base(None), "codex");
    let long = codex_member_base(Some(&format!("/w/{}", "d".repeat(100))));
    assert_eq!(long.len(), MAX_MEMBER_LEN);
}

#[test]
fn a_codex_session_takes_the_hooks_id_and_directory_and_a_command_the_thread_id() {
    let input = serde_json::json!({"session_id": "s-1", "cwd": "/w/app"});
    let hook = codex_session(true, Some(&input), Some("t-9".into())).unwrap();
    assert_eq!(
        (hook.id.as_str(), hook.cwd.as_deref()),
        ("s-1", Some("/w/app"))
    );
    // standard input is the hook's: a command does not read an id from it
    let command = codex_session(false, Some(&input), Some("t-9".into())).unwrap();
    assert_eq!(command.id, "t-9");
    assert!(codex_session(false, None, None).is_none());
    assert!(codex_session(false, None, Some("not plain".into())).is_none());
}

#[test]
fn the_session_directory_is_the_records_and_else_the_codex_hooks() {
    let found = Found {
        session_id: "s".into(),
        name: None,
        cwd: "/w/record".into(),
        pid: 1,
    };
    let codex = codex_session(
        true,
        Some(&serde_json::json!({"cwd": "/w/codex"})),
        Some("t".into()),
    );
    assert_eq!(
        session_dir_of(Some(&found), codex.as_ref()).as_deref(),
        Some("/w/record")
    );
    assert_eq!(
        session_dir_of(None, codex.as_ref()).as_deref(),
        Some("/w/codex")
    );
    assert_eq!(session_dir_of(None, None), None);
}

#[test]
fn a_codex_session_is_looked_for_only_when_asked_and_no_name_was_typed() {
    let codex = Who {
        codex: true,
        ..Who::default()
    };
    let input = HookInput {
        value: Some(serde_json::json!({"session_id": "s-1"})),
        ..HookInput::default()
    };
    let found = codex_for(&codex, false, true, &input);
    assert_eq!(found.map(|c| c.id).as_deref(), Some("s-1"));
    assert!(codex_for(&codex, true, true, &input).is_none());
    assert!(codex_for(&Who::default(), false, true, &input).is_none());
}

#[test]
fn a_typed_name_and_the_discovery_flags_are_what_the_caller_says_of_itself() {
    let named = Who {
        as_member: Some("ann".into()),
        ..Who::default()
    };
    let discover = Who {
        discover: true,
        ..Who::default()
    };
    let codex = Who {
        codex: true,
        ..Who::default()
    };
    assert_eq!(declared_name(&named).as_deref(), Some("ann"));
    assert!(discover_asked(&discover));
    for who in [&named, &discover, &codex] {
        assert!(names_itself(who), "{who:?}");
    }
    assert!(!names_itself(&Who::default()));
}

use super::*;
use serde_json::json;

const BIN: &str = "/opt/klatch/klatch";

fn inbox_entries(v: &Value) -> Vec<Value> {
    v["hooks"]["SessionStart"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["hooks"].as_array().cloned().unwrap_or_default())
        .filter(|h| is_wake_inbox(h))
        .collect()
}

#[test]
fn the_inbox_wake_is_a_plain_async_session_start_hook_with_no_rewake_and_no_timeout() {
    let mut v = merge_hooks(None, BIN, None, true).unwrap();
    set_wake_inbox(&mut v, BIN, Switch::On).unwrap();
    let found = inbox_entries(&v);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0]["command"],
        "/opt/klatch/klatch --discover wake --inbox"
    );
    assert_eq!(found[0]["async"], true);
    assert!(found[0].get("asyncRewake").is_none());
    assert!(found[0].get("timeout").is_none());
    assert!(
        v["hooks"].get("Stop").is_none(),
        "one watcher per session, not one per turn"
    );
    let once = v.clone();
    set_wake_inbox(&mut v, BIN, Switch::On).unwrap();
    assert_eq!(v, once);
}

#[test]
fn the_inbox_wake_and_the_rewake_wake_are_two_consents_that_leave_each_other_alone() {
    let mut v = merge_hooks(None, BIN, None, true).unwrap();
    set_wake_inbox(&mut v, BIN, Switch::On).unwrap();
    set_wake(&mut v, BIN, Switch::On).unwrap();
    assert_eq!(
        inbox_entries(&v).len(),
        1,
        "wake does not rewrite the inbox entry"
    );
    set_wake(&mut v, BIN, Switch::Off).unwrap();
    assert_eq!(
        inbox_entries(&v).len(),
        1,
        "wake off leaves the inbox entry"
    );
    set_wake_inbox(&mut v, BIN, Switch::Off).unwrap();
    assert!(inbox_entries(&v).is_empty());
    assert_eq!(
        v["hooks"]["SessionStart"].as_array().unwrap().len(),
        1,
        "the session start hook stays"
    );
}

#[test]
fn an_inbox_entry_is_not_the_rewake_watcher_and_is_its_own_kind() {
    let hook = json!({"command": "/opt/klatch/klatch --discover wake --inbox", "async": true});
    assert!(!is_wake(&hook));
    assert!(is_wake_inbox(&hook));
    assert_eq!(hook_kind("SessionStart", &hook), Some(HookKind::WakeInbox));
    let old = json!({"command": "/opt/klatch/klatch --discover wake --timeout 3500"});
    assert!(is_wake(&old) && !is_wake_inbox(&old));
}

#[test]
fn the_inbox_wake_refuses_a_settings_file_of_the_wrong_shape() {
    assert!(set_wake_inbox(&mut json!({"hooks": {"SessionStart": 3}}), BIN, Switch::On).is_err());
}

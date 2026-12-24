//! The blocking Stop hook of a headless worker (#3059, #3157): with `--stop-mail`, a Stop that finds unread mail
//! addressed to the member blocks once and hands the mail over as the reason, so the worker continues. Fixture hook
//! inputs through the real binary in a throwaway store.
mod common;

use common::*;

const STOP: &str = r#"{"session_id":"s-w","hook_event_name":"Stop","cwd":"/tmp"}"#;
const STOP_AGAIN: &str =
    r#"{"session_id":"s-w","hook_event_name":"Stop","cwd":"/tmp","stop_hook_active":true}"#;

fn stop(h: &Home, payload: &str, flag: bool) -> String {
    let mut args = vec!["hook", "--event", "Stop"];
    if flag {
        args.push("--stop-mail");
    }
    let o = hook_with_payload(h, Some("worker"), payload, &args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn room_with_a_worker() -> Home {
    let h = Home::new().with_store();
    assert!(h.run("worker", &["join", "lab"]).status.success());
    assert!(h.run("boss", &["join", "lab"]).status.success());
    h
}

#[test]
fn unread_mail_for_the_member_blocks_the_stop_once_and_is_the_reason() {
    let h = room_with_a_worker();
    assert!(
        h.run("boss", &["post", "lab", "@worker MARK-ONE please look"])
            .status
            .success()
    );
    let text = stop(&h, STOP, true);
    let v: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("not json: {text}"));
    assert_eq!(v["decision"], "block", "{text}");
    assert!(v["reason"].as_str().unwrap().contains("MARK-ONE"), "{text}");
    // the mail was delivered: a second Stop with nothing new does not block again
    assert_eq!(stop(&h, STOP, true).trim(), "");
}

#[test]
fn a_stop_that_follows_a_block_is_always_allowed() {
    let h = room_with_a_worker();
    assert!(
        h.run("boss", &["post", "lab", "@worker MARK-TWO"])
            .status
            .success()
    );
    assert_eq!(stop(&h, STOP_AGAIN, true).trim(), "");
}

#[test]
fn without_the_flag_nothing_blocks_and_chatter_not_for_the_member_does_not_block() {
    let h = room_with_a_worker();
    assert!(
        h.run("boss", &["post", "lab", "@worker MARK-THREE"])
            .status
            .success()
    );
    assert_eq!(stop(&h, STOP, false).trim(), "");
    let h2 = room_with_a_worker();
    assert!(
        h2.run("boss", &["post", "lab", "plain chatter for nobody"])
            .status
            .success()
    );
    assert_eq!(stop(&h2, STOP, true).trim(), "");
}

//! A typed `KLATCH_NAME` is a persistent seat from its next start (#2771): the first session to run a hook under it
//! holds it, a second is refused and told who holds it, `klatch seat claim --takeover` displaces the holder, and the
//! displaced session is then refused with `seat-superseded`. `KLATCH_SEAT=ephemeral` keeps the old shared name.
mod common;

use common::*;

fn hook(h: &Home, name: &str, sid: &str, event: &str, ephemeral: bool) -> std::process::Output {
    let input = format!(r#"{{"session_id":"{sid}","hook_event_name":"{event}"}}"#);
    let args = ["hook", "--event", event];
    let mut c = h.command_at(name, &args, &h.0, &h.0);
    if ephemeral {
        c.env("KLATCH_SEAT", "ephemeral");
    }
    use std::io::Write;
    use std::process::Stdio;
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn a_typed_name_is_a_seat_the_second_session_is_refused_and_a_takeover_fences_the_first() {
    let h = Home::new().with_store();
    let first = hook(&h, "landing", "sess-one", "SessionStart", false);
    assert!(
        text(&first).contains("is now a persistent seat"),
        "{}",
        text(&first)
    );
    // a second session typing the same name is refused and the holder is named
    let second = hook(&h, "landing", "sess-two", "SessionStart", false);
    let t = text(&second);
    assert!(t.contains("seat-held"), "{t}");
    assert!(t.contains("--takeover"), "{t}");
    // the takeover by the second session, then the first is superseded
    let claim = h.run(
        "landing",
        &[
            "seat",
            "claim",
            "landing",
            "--takeover",
            "--session",
            "sess-two",
        ],
    );
    assert!(claim.status.success(), "{}", text(&claim));
    assert!(text(&claim).contains("epoch 2"), "{}", text(&claim));
    let old = hook(&h, "landing", "sess-one", "UserPromptSubmit", false);
    assert!(text(&old).contains("seat-superseded"), "{}", text(&old));
    // the new holder goes on
    let new = hook(&h, "landing", "sess-two", "UserPromptSubmit", false);
    assert!(!text(&new).contains("seat"), "{}", text(&new));
}

#[test]
fn the_ephemeral_opt_out_keeps_a_typed_name_shared_as_before() {
    let h = Home::new();
    hook(&h, "shared", "sess-one", "SessionStart", true);
    let second = hook(&h, "shared", "sess-two", "SessionStart", true);
    assert!(!text(&second).contains("seat"), "{}", text(&second));
    let claim = h.run(
        "shared",
        &["seat", "claim", "shared", "--session", "sess-one"],
    );
    assert!(text(&claim).contains("claimed"), "{}", text(&claim));
}

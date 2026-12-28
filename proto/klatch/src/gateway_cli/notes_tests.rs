//! A post, ask or dm over the gateway says what klatch saw of the addressee, as the direct command does (#3252).

use super::Call;
use super::tests::{World, call, post};
use crate::client::Client;

/// `bob` is a member of room `r`, seen just now.
fn pair(w: &World) -> (Client, Client) {
    let (mut alice, mut bob) = (w.member("alice"), w.member("bob"));
    // both in "r": a dm note is judged by the rooms the sender is in
    call(&mut alice, post("r", "here")).unwrap();
    call(&mut bob, post("r", "here")).unwrap();
    (alice, bob)
}

fn dm(member: &str, body: &str) -> Call {
    Call::Dm {
        member: member.into(),
        body: body.into(),
        label: None,
    }
}

#[test]
fn a_post_and_an_ask_naming_a_member_seen_just_now_say_so() {
    let w = World::new("gwcli-notes-post");
    let (mut alice, _bob) = pair(&w);
    let (_, err) = call(&mut alice, post("r", "@bob hi")).unwrap();
    assert!(
        err.contains("@bob was seen") && err.contains("not proof"),
        "{err}"
    );
    let ask = Call::Ask {
        room: "r".into(),
        text: "@bob review: PR 1".into(),
        scope: None,
        refs: vec![],
    };
    let (_, err) = call(&mut alice, ask).unwrap();
    assert!(err.contains("@bob was seen"), "{err}");
}

#[test]
fn a_post_naming_no_member_says_so_and_one_naming_no_one_says_nothing() {
    let w = World::new("gwcli-notes-unknown");
    let (mut alice, _bob) = pair(&w);
    let (_, err) = call(&mut alice, post("r", "@nobody hi")).unwrap();
    assert!(err.contains("no member named @nobody"), "{err}");
    let (_, err) = call(&mut alice, post("r", "plain words")).unwrap();
    assert!(!err.contains('@'), "{err}");
}

#[test]
fn a_dm_and_an_ask_to_a_member_say_what_was_seen_of_it() {
    let w = World::new("gwcli-notes-dm");
    let (mut alice, mut bob) = pair(&w);
    let (_, err) = call(&mut alice, dm("bob", "please reply")).unwrap();
    assert!(err.contains("@bob was seen"), "{err}");
    let ask = Call::AskTo {
        member: "bob".into(),
        text: "review: PR 1".into(),
    };
    let (_, err) = call(&mut alice, ask).unwrap();
    assert!(err.contains("@bob was seen"), "{err}");
    bob.set_status("r", "done: leaving").unwrap();
    let (_, err) = call(&mut alice, dm("bob", "still there?")).unwrap();
    assert!(
        err.contains("bob said done") && !err.contains("@bob was seen"),
        "{err}"
    );
}

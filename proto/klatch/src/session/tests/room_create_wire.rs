//! #2339 over the wire: a `read` of a name no one made writes nothing, so the `post` that follows is still a creation.

use super::*;

#[test]
fn a_read_before_a_post_does_not_skip_the_room_creation_capability() {
    let g = gateway();
    let human = Principal::unattributed("admin");
    g.admin_set_room_creation_granted(&human, true).unwrap();
    for bounded in [
        json!({"room": "fresh"}),
        json!({"room": "fresh", "max_messages": 5}),
    ] {
        let frames = run(
            &g,
            &bob(),
            &[
                req("r", "read", bounded),
                req("p", "post", json!({"room": "fresh", "body": "hi"})),
                req("w", "who", json!({"room": "fresh"})),
            ],
        );
        assert!(response(&frames, "r").0, "{frames:?}");
        let (ok, _, err) = response(&frames, "p");
        assert!(!ok, "the post made the room: {frames:?}");
        assert!(err.unwrap().1.contains("room"), "{frames:?}");
        assert_eq!(response(&frames, "w").1.unwrap()["members"], json!([]));
    }
}

#[test]
fn a_status_or_mute_over_the_wire_cannot_make_a_room_without_the_capability() {
    let g = gateway();
    let human = Principal::unattributed("admin");
    g.admin_set_room_creation_granted(&human, true).unwrap();
    for (method, params) in [
        ("status", json!({"room": "fresh", "status": "busy"})),
        ("mute", json!({"room": "fresh", "muted": true})),
    ] {
        let frames = run(&g, &bob(), &[req("x", method, params)]);
        let (ok, _, err) = response(&frames, "x");
        assert!(!ok, "{method}: {frames:?}");
        assert_eq!(err.unwrap().0, "refused", "{method}");
    }
}

#[test]
fn an_ack_frame_before_a_post_does_not_skip_the_room_creation_capability() {
    let g = gateway();
    let human = Principal::unattributed("admin");
    g.admin_set_room_creation_granted(&human, true).unwrap();
    let frames = run(
        &g,
        &bob(),
        &[
            json!({"v":1,"type":"ack","room":"fresh","seq":3}),
            req("p", "post", json!({"room": "fresh", "body": "hi"})),
        ],
    );
    let (ok, _, err) = response(&frames, "p");
    assert!(!ok, "the post made the room: {frames:?}");
    assert_eq!(err.unwrap().0, "refused");
}

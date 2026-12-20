use super::*;

#[test]
fn an_idle_member_not_seen_lately_is_shown_as_not_watching() {
    // a live watcher touches presence every few seconds, so an idle session last seen minutes ago has none (#2777)
    let text = render_who(
        &[
            peer("quiet", 1000 - 600, Some("idle (auto)")),
            peer("watching", 1000 - 5, Some("idle (auto)")),
            peer("busy", 1000 - 600, Some("working (auto)")),
            peer("manual", 1000 - 600, Some("done")),
        ],
        1000,
        true,
    );
    let line = |n: &str| text.lines().find(|l| l.starts_with(n)).unwrap().to_string();
    assert!(line("quiet").contains("\tnot watching: idle"), "{text}");
    assert!(line("quiet").contains("next prompt or start"), "{text}");
    for n in ["watching", "busy", "manual"] {
        assert!(!line(n).contains("not watching"), "{n}: {text}");
    }
}

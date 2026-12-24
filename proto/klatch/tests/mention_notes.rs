//! A post that names a member says when no one is addressed (#2777): a prefix such as `@product` for `product-fb`.
mod common;

use common::*;

fn stderr(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn a_prefix_of_a_member_name_is_said_to_address_no_one_and_the_right_name_is_offered() {
    let h = Home::new();
    h.ok("product-fb", &["join", "lobby"]);
    h.ok("landing-50", &["join", "lobby"]);
    let out = h.run("landing-50", &["post", "lobby", "@product please reply"]);
    assert!(out.status.success());
    let err = stderr(&out);
    assert!(err.contains("no member named @product"), "{err}");
    assert!(err.contains("@product-fb"), "{err}");
}

#[test]
fn a_post_naming_a_live_member_has_no_note() {
    let h = Home::new();
    h.ok("product-fb", &["join", "lobby"]);
    h.ok("landing-50", &["join", "lobby"]);
    let out = h.run("landing-50", &["post", "lobby", "@product-fb please reply"]);
    assert!(out.status.success());
    assert!(
        !stderr(&out).contains("no member named"),
        "{}",
        stderr(&out)
    );
}

fn stdout(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// #3188: the confirmation line itself says no one was addressed, so an agent that reads only that line is not told the
/// message was delivered to a name that is in no room.
#[test]
fn the_confirmation_line_names_a_recipient_who_is_not_in_the_room() {
    let h = Home::new();
    h.ok("landing-50", &["join", "lobby"]);
    let out = h.run(
        "landing-50",
        &["post", "lobby", "@nobody", "please", "reply"],
    );
    assert!(out.status.success(), "the message is saved: exit stays 0");
    let line = stdout(&out);
    assert!(
        line.starts_with("posted (queued; not proof of read;"),
        "{line}"
    );
    assert!(
        line.contains("not addressed: @nobody is not in this room"),
        "{line}"
    );
}

#[test]
fn the_confirmation_line_is_unchanged_when_every_named_member_is_in_the_room() {
    let h = Home::new();
    h.ok("product-fb", &["join", "lobby"]);
    h.ok("landing-50", &["join", "lobby"]);
    let out = h.run(
        "landing-50",
        &["post", "lobby", "@product-fb", "please", "reply"],
    );
    assert_eq!(stdout(&out), "posted (queued; not proof of read)\n");
    let plain = h.run("landing-50", &["post", "lobby", "no", "names", "here"]);
    assert_eq!(stdout(&plain), "posted (queued; not proof of read)\n");
}

#[test]
fn only_the_absent_names_are_listed_when_some_are_in_the_room() {
    let h = Home::new();
    h.ok("product-fb", &["join", "lobby"]);
    h.ok("landing-50", &["join", "lobby"]);
    let out = h.run(
        "landing-50",
        &[
            "post",
            "lobby",
            "@product-fb",
            "and",
            "@ghost",
            "and",
            "@phantom",
        ],
    );
    let line = stdout(&out);
    assert!(
        line.contains("@ghost") && line.contains("@phantom"),
        "{line}"
    );
    assert!(!line.contains("@product-fb"), "{line}");
}

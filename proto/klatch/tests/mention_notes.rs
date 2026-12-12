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

//! #2854: a typed name equal to a credentialed member's name is accepted but renamed, with no role, clearance or
//! sealed-label keys, and the typed user is told. The worker holding the key bundle is still the member.
mod common;

use common::*;
use std::process::Output;

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn a_typed_name_of_a_credentialed_worker_is_renamed_and_told_why() {
    let h = Home::new();
    let bundle = h.0.join("w-1.bundle");
    let o = h.launcher(&[
        "worker",
        "issue",
        "w-1",
        "--clearance",
        "internal",
        "--out",
        bundle.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        h.worker(&bundle, &["post", "r", "from the worker"])
            .status
            .success()
    );

    // the same name typed by a process with no key bundle
    let o = h.run("w-1", &["post", "r", "from a typed name"]);
    let said = text(&o);
    assert!(o.status.success(), "{said}");
    assert!(said.contains("w-1-unverified"), "{said}");
    assert!(said.contains("credential"), "{said}");

    let read = text(&h.worker(&bundle, &["read", "r"]));
    let typed_line = read
        .lines()
        .find(|l| l.contains("from a typed name"))
        .unwrap_or_else(|| panic!("{read}"));
    assert!(typed_line.contains("w-1-unverified"), "{typed_line}");
    assert!(typed_line.contains("(unverified)"), "{typed_line}");
}

#[test]
fn a_typed_name_that_no_credential_holds_is_not_renamed() {
    let h = Home::new();
    let o = h.run("dave", &["post", "r", "hello"]);
    let said = text(&o);
    assert!(o.status.success(), "{said}");
    assert!(!said.contains("dave-unverified"), "{said}");
}

//! `klatch admin recover --label` takes a code only when it opens a sealed text of that label (#2368).
mod common;

use common::admin::*;
use common::pty::*;
use common::*;

/// The key files of the home whose name marks them as the key of the label `private`.
fn label_files(h: &Home) -> Vec<std::path::PathBuf> {
    files_under(&h.0.join("keys"))
        .into_iter()
        .filter(|p| p.to_string_lossy().contains(".label.private"))
        .collect()
}

#[test]
fn the_store_code_is_refused_for_a_label_and_the_labels_own_code_is_taken() {
    let h = Home::new();
    for args in [
        &["clear", "alice", "private"][..],
        &["label", "vault", "private"],
        &["seal-label", "private"],
    ] {
        let r = h.admin(args, &[]);
        assert!(r.ok(), "{args:?}: {}", r.text);
    }
    h.ok("alice", &["post", "vault", "sealed words"]);
    let shown = h.admin(&["recovery"], &["recovery"]);
    assert!(shown.ok(), "{}", shown.text);
    let own = shown
        .text
        .lines()
        .find_map(|l| l.trim().strip_prefix("label private: "))
        .expect("a code for the label")
        .to_string();
    let store_code = recovery_code_of(&h);
    let file = label_files(&h).pop().expect("a label key file");
    std::fs::remove_file(file).unwrap();

    let recover = ["recover", "--label", "private"];
    let wrong = h.admin(&recover, &["recover", &store_code]);
    assert!(!wrong.ok(), "the store code was taken:\n{}", wrong.text);
    assert_has(&wrong.text, &["does not open", "nothing was changed"]);
    assert_lacks(&wrong.text, &["the key is back"]);
    assert!(label_files(&h).is_empty(), "a key was stored");

    let right = h.admin(&recover, &["recover", &own]);
    assert!(right.ok(), "{}", right.text);
    assert_has(&right.text, &["the key is back"]);
    assert_eq!(label_files(&h).len(), 1);
}

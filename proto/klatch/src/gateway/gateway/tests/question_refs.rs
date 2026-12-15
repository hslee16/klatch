//! Refs on a question (#2767, as on an ask, #1318): stored beside it, shown by `open_questions`, never from the text.
//! A scope still belongs to an ask only, and a plain message carries neither.

use super::*;
use crate::domain::AskRef;

fn pr(value: &str) -> AskRef {
    AskRef {
        kind: "pr".into(),
        value: value.into(),
        ..Default::default()
    }
}

#[test]
fn a_question_stores_its_refs_and_open_questions_shows_them() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    let seq = g
        .post_ask(
            &alice(),
            ("r", "question: why?", None),
            None,
            &[pr("o/r#1")],
        )
        .unwrap()
        .seq;
    let found = g.open_questions(&alice(), "r", false).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].seq, seq);
    assert_eq!(found[0].refs, vec![pr("o/r#1")]);
    // the stored message carries them too, so `read` shows them
    g.join(&bob(), "r").unwrap();
    let read = g.read(&bob(), "r", false).unwrap();
    assert_eq!(read.iter().find(|m| m.seq == seq).unwrap().refs.len(), 1);
}

#[test]
fn a_question_with_no_refs_has_none_and_does_not_borrow_an_asks() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.post_ask(
        &alice(),
        ("r", "seeking: do: x", None),
        None,
        &[pr("o/r#2")],
    )
    .unwrap();
    g.post_labeled(&alice(), ("r", "question: plain?", None))
        .unwrap();
    let found = g.open_questions(&alice(), "r", false).unwrap();
    assert!(found[0].refs.is_empty());
}

#[test]
fn a_scope_is_still_for_an_ask_only_and_refs_still_refuse_a_plain_message() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    for (body, scope, refs) in [
        ("question: why?", Some("project:acme"), vec![]),
        ("question: why?", Some("project:acme"), vec![pr("#1")]),
        ("just talking", None, vec![pr("#1")]),
    ] {
        let e = g.post_ask(&alice(), ("r", body, None), scope, &refs);
        assert!(matches!(e, Err(Error::Invalid(_))), "{body}: {e:?}");
    }
    assert!(g.read(&bob(), "r", false).unwrap().is_empty());
}

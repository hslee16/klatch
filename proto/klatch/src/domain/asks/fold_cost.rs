//! What a fold of open asks and questions looks at grows with the history, not with its square (#2973): each ask or
//! question looks only at the messages that name it.

use super::*;
use crate::domain::{Attribution, open_questions};

fn msg(seq: i64, sender: &str, body: String) -> Message {
    Message {
        id: format!("id{seq}"),
        seq,
        sender: sender.into(),
        attribution: Attribution::Unattributed,
        label: "public".into(),
        body,
        ts: 10,
        kind: None,
        payload: None,
        advisory: false,
        directive: false,
        scope: None,
        refs: Vec::new(),
    }
}

/// `n` closed exchanges opened with `word`, each with one answer, then one that stays open.
fn history(word: &str, n: i64) -> Vec<Message> {
    let mut all = Vec::new();
    for i in 0..n {
        let seq = 2 * i + 1;
        all.push(msg(seq, "a", format!("{word} a limit")));
        all.push(msg(seq + 1, "b", format!("answer to #{seq}: 5")));
    }
    all.push(msg(2 * n + 1, "a", format!("{word} still open")));
    all
}

fn cost(f: impl FnOnce() -> usize) -> usize {
    LOOKED.with(|c| c.set(0));
    assert_eq!(f(), 1, "only the last one is open");
    LOOKED.with(std::cell::Cell::get)
}

#[test]
fn the_open_ask_fold_looks_at_each_word_a_few_times_at_most() {
    let messages = history(ASK_PREFIX, 1_000);
    let looked = cost(|| open_asks(&messages, &[]).len());
    assert!(looked <= 8 * messages.len(), "looked at {looked}");
}

#[test]
fn the_open_question_fold_looks_at_each_word_a_few_times_at_most() {
    let messages = history(crate::domain::QUESTION_PREFIX, 1_000);
    let looked = cost(|| open_questions(&messages, 20, false).len());
    assert!(looked <= 8 * messages.len(), "looked at {looked}");
}

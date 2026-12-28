use super::{RoomOwed, prefinish_lines};
use crate::domain::{Attribution, Goal, Message, OpenAsk, Part, PartState};

fn msg(seq: i64, sender: &str, body: &str) -> Message {
    Message {
        id: String::new(),
        seq,
        sender: sender.into(),
        attribution: Attribution::Verified,
        label: String::new(),
        body: body.into(),
        ts: 0,
        kind: None,
        payload: None,
        advisory: false,
        directive: false,
        scope: None,
        refs: Vec::new(),
    }
}

fn ask(seq: i64, sender: &str, text: &str) -> OpenAsk {
    OpenAsk {
        seq,
        sender: sender.into(),
        text: text.into(),
        ..OpenAsk::default()
    }
}

fn part(seq: i64, state: PartState) -> Part {
    Part {
        seq,
        text: "text".into(),
        after: None,
        state,
    }
}

fn owed(room: &str, asks: &[OpenAsk], goals: &[Goal], messages: &[Message]) -> Vec<String> {
    prefinish_lines(
        "me",
        &[RoomOwed {
            room,
            asks,
            goals,
            messages,
        }],
    )
}

#[test]
fn nothing_owed_prints_nothing() {
    assert!(owed("lab", &[], &[], &[]).is_empty());
}

#[test]
fn an_ask_is_for_me_when_it_names_me_or_sits_in_a_dm_and_is_not_mine() {
    let asks = [
        ask(1, "ann", "@me look"),
        ask(2, "ann", "anyone"),
        ask(3, "me", "@me note"),
        ask(4, "ann", "@me again"),
    ];
    let said = [msg(5, "me", "answer to #4: done")];
    assert_eq!(
        owed("lab", &asks, &[], &said),
        ["klatch: asks for you with no reply: lab #1"]
    );
    assert_eq!(
        owed("dm.ann.me", &asks[1..3], &[], &[]),
        ["klatch: asks for you with no reply: dm.ann.me #2"]
    );
}

#[test]
fn a_mention_counts_only_when_plain_from_another_and_after_my_last_message() {
    let messages = [
        msg(1, "ann", "@me early"),
        msg(2, "me", "hello"),
        msg(3, "ann", "seeking: review: @me"),
        msg(4, "ann", "answer to #3: @me"),
        msg(5, "ann", "@me late"),
    ];
    assert_eq!(
        owed("lab", &[], &[], &messages),
        ["klatch: mentions of you with no reply: lab #5"]
    );
}

#[test]
fn held_and_waiting_parts_follow_asks_and_mentions_and_a_long_list_is_counted() {
    let goals = [Goal {
        seq: 1,
        text: "goal".into(),
        parts: vec![
            part(2, PartState::Held("me".into())),
            part(3, PartState::Held("ann".into())),
            part(4, PartState::Blocked(2)),
            part(5, PartState::Blocked(3)),
        ],
    }];
    let asks: Vec<OpenAsk> = (10..20).map(|s| ask(s, "ann", "@me")).collect();
    let said = [msg(30, "ann", "@me")];
    assert_eq!(
        owed("lab", &asks, &goals, &said),
        [
            "klatch: asks for you with no reply: lab #10, lab #11, lab #12, lab #13, lab #14, lab #15, lab #16, lab #17 and 2 more",
            "klatch: mentions of you with no reply: lab #30",
            "klatch: parts you hold that are not done: lab #2",
            "klatch: parts that wait on yours: lab #4",
        ]
    );
}

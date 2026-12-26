use crate::domain::{HandoffChain, HandoffWord, handoff_chain};

fn words(rows: &[(i64, &'static str, i64, &'static str)]) -> Vec<HandoffWord<'static>> {
    rows.iter()
        .map(|&(seq, sender, ts, head)| HandoffWord {
            seq,
            sender,
            ts,
            head,
        })
        .collect()
}

fn link(member: &str, seconds: i64) -> (String, i64) {
    (member.to_string(), seconds)
}

#[test]
fn two_parallel_asks_and_one_that_depends_on_them_give_the_dependent_path() {
    let got = handoff_chain(&words(&[
        (1, "lead", 0, "seeking: a"),
        (2, "lead", 1, "seeking: b"),
        (3, "fast", 100, "answer to #1: x"),
        (4, "slow", 300, "answer to #2: y"),
        (5, "lead", 310, "seeking: c"),
        (6, "third", 500, "answer to #5: z"),
    ]));
    assert_eq!(
        got,
        Some(HandoffChain {
            seconds: 499,
            start: "lead".into(),
            links: vec![link("slow", 299), link("lead", 10), link("third", 190)],
        })
    );
}

#[test]
fn an_answer_waits_for_what_reached_its_member_last_not_only_its_ask() {
    // b was asked at 0 and only then asked c, whose answer arrived before b answered
    let got = handoff_chain(&words(&[
        (1, "a", 0, "seeking: outer"),
        (2, "b", 10, "seeking: inner"),
        (3, "c", 200, "answer to #2: x"),
        (4, "b", 220, "answer to #1: y"),
    ]))
    .unwrap();
    assert_eq!(got.start, "a");
    assert_eq!(
        got.links,
        vec![link("b", 10), link("c", 190), link("b", 20)]
    );
}

#[test]
fn an_answer_to_oneself_or_to_nothing_makes_no_chain() {
    let own = words(&[
        (1, "a", 0, "seeking: x"),
        (2, "a", 50, "answer to #1: me"),
        (3, "b", 60, "answer to #99: none"),
        (4, "b", 70, "closed #1"),
    ]);
    assert_eq!(handoff_chain(&own), None);
}

#[test]
fn a_long_chain_shows_its_start_and_latest_links() {
    let chain = HandoffChain {
        seconds: 14,
        start: "a".into(),
        links: (1..=14).map(|i| link(&format!("m{i}"), 1)).collect(),
    };
    let line = chain.line();
    assert!(
        line.starts_with("critical path of asks and answers: 14s: a, 2 more, m3 +1s,"),
        "{line}"
    );
    assert!(line.ends_with("m14 +1s"), "{line}");
}

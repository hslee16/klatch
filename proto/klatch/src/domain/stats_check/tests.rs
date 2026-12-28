use super::*;
use crate::domain::{Attribution, Part, PartTimes};

const NOW: i64 = 100_000;

fn member(name: &str, ago: i64, status: Option<&str>) -> MemberInfo {
    MemberInfo {
        name: name.into(),
        joined: 0,
        last_seen: NOW - ago,
        status: status.map(Into::into),
        status_ts: 0,
        parent: None,
        parked: None,
        kind: None,
        place: None,
        mode: None,
        advisory: false,
        evidence: Default::default(),
        harness_shown: None,
        declared_harness: None,
        seat: None,
    }
}

fn msg(seq: i64, sender: &str, body: &str, ago: i64) -> Message {
    Message {
        seq,
        sender: sender.into(),
        body: body.into(),
        ts: NOW - ago,
        id: String::new(),
        attribution: Attribution::Verified,
        label: String::new(),
        kind: None,
        payload: None,
        advisory: false,
        directive: false,
        scope: None,
        refs: Vec::new(),
    }
}

fn claim(path: &str, owner: &str) -> Claim {
    Claim {
        path: path.into(),
        owner: owner.into(),
        reason: "SECRET".into(),
        expires: NOW + 60,
        scope: String::new(),
        since: NOW - 60,
    }
}

fn goal(states: &[PartState]) -> Goal {
    Goal {
        seq: 1,
        text: "SECRET".into(),
        parts: states
            .iter()
            .enumerate()
            .map(|(i, s)| Part {
                seq: i as i64 + 2,
                text: "SECRET".into(),
                after: None,
                state: s.clone(),
            })
            .collect(),
    }
}

/// Parts posted `ago` seconds back; `done` is how long each took, when it is done.
fn times(ago: i64, done: &[Option<(i64, &str)>]) -> GoalTimes {
    GoalTimes {
        seq: 1,
        at: NOW - ago,
        parts: done
            .iter()
            .enumerate()
            .map(|(i, d)| PartTimes {
                seq: i as i64 + 2,
                after: None,
                posted: NOW - ago,
                done: d.map(|(took, who)| (NOW - ago + took, who.to_string())),
                done_seq: 0,
            })
            .collect(),
    }
}

#[derive(Default)]
struct Room {
    asks: Vec<OpenAsk>,
    goals: Vec<Goal>,
    goal_times: Vec<GoalTimes>,
    claims: Vec<Claim>,
    members: Vec<MemberInfo>,
    history: Vec<Message>,
    messages: i64,
    status: i64,
    pr_cap: Option<i64>,
}

impl Room {
    fn check(&self) -> Vec<String> {
        check_room(
            &CheckRoom {
                room: "lab",
                asks: &self.asks,
                goals: &self.goals,
                goal_times: &self.goal_times,
                claims: &self.claims,
                members: &self.members,
                history: &self.history,
                messages: self.messages,
                status_messages: self.status,
                pr_cap: self.pr_cap,
            },
            &CheckRules::default(),
            NOW,
        )
    }

    fn rules_hit(&self) -> Vec<String> {
        let mut r: Vec<String> = self
            .check()
            .iter()
            .map(|l| l.split(' ').next().unwrap().to_string())
            .collect();
        r.dedup();
        r
    }
}

fn working(quiet: i64) -> Room {
    Room {
        goals: vec![goal(&[PartState::Held("bo".into())])],
        goal_times: vec![times(quiet, &[None])],
        members: vec![member("bo", quiet, None)],
        history: vec![msg(5, "bo", "SECRET", quiet)],
        ..Room::default()
    }
}

#[test]
fn a_busy_goal_trips_nothing_and_a_quiet_one_names_member_room_and_part() {
    assert_eq!(working(10).check(), Vec::<String>::new());
    let quiet = working(4000);
    assert_eq!(
        quiet.rules_hit(),
        ["silent_member", "silent_room", "idle_part"]
    );
    assert!(!quiet.check().join("\n").contains("SECRET"));
}

#[test]
fn a_member_that_said_done_is_not_silent() {
    let mut r = working(1000);
    r.members = vec![member("bo", 1000, Some("done"))];
    assert_eq!(r.check(), Vec::<String>::new());
}

#[test]
fn a_mention_is_unanswered_until_its_member_posts() {
    let mut r = Room {
        members: vec![member("bo", 0, None), member("al", 0, None)],
        history: vec![msg(1, "al", "@bo SECRET", 901)],
        ..Room::default()
    };
    assert_eq!(
        r.check(),
        ["unanswered_mention room=lab member=bo message=#1 age_secs=901"]
    );
    r.history.push(msg(2, "bo", "ok", 1));
    assert_eq!(r.check(), Vec::<String>::new());
}

#[test]
fn a_claim_is_stale_when_its_holder_is_unseen_and_its_path_is_not_printed() {
    let mut r = Room {
        claims: vec![claim("secret/path.rs", "bo"), claim("ask:7", "gone")],
        members: vec![member("bo", 3600, None)],
        ..Room::default()
    };
    assert_eq!(
        r.check(),
        [
            "stale_claim room=lab member=bo claim=path unseen_secs=3600",
            "stale_claim room=lab member=gone claim=ask:7 unseen_secs=not_listed",
        ]
    );
    r.claims.pop();
    r.members = vec![member("bo", 10, None)];
    assert_eq!(r.check(), Vec::<String>::new());
}

#[test]
fn a_straggler_needs_a_finished_sibling_of_another_member() {
    let held = PartState::Held("bo".into());
    let mut r = Room {
        goals: vec![goal(&[PartState::Done, held])],
        goal_times: vec![times(400, &[Some((100, "al")), None])],
        history: vec![msg(5, "bo", "x", 10)],
        ..Room::default()
    };
    assert_eq!(
        r.check(),
        ["straggler room=lab part=#3 member=bo open_secs=400 median_secs=100"]
    );
    r.goal_times = vec![times(400, &[Some((200, "al")), None])];
    assert_eq!(r.check(), Vec::<String>::new(), "within three medians");
    r.goal_times = vec![times(400, &[Some((100, "bo")), None])];
    assert_eq!(r.check(), Vec::<String>::new(), "nobody else finished");
}

#[test]
fn a_status_share_over_half_of_enough_messages_is_a_finding() {
    let mut r = Room {
        messages: 20,
        status: 11,
        ..Room::default()
    };
    assert_eq!(
        r.check(),
        ["status_share room=lab status_messages=11 messages=20 pct=55"]
    );
    r.status = 10;
    assert_eq!(r.check(), Vec::<String>::new());
    r.messages = 19;
    r.status = 19;
    assert_eq!(r.check(), Vec::<String>::new(), "too few to say");
}

#[test]
fn a_rules_file_sets_known_keys_only() {
    let set = CheckRules::parse("# c\n\n part_idle_secs = 5 \n").unwrap();
    assert_eq!(set.part_idle_secs, 5);
    assert_eq!(set.unanswered_secs, 900);
    for bad in [
        "x = 1",
        "part_idle_secs",
        "part_idle_secs = -1",
        "part_idle_secs = 1\npart_idle_secs = 1",
    ] {
        assert!(CheckRules::parse(bad).is_err(), "{bad}");
    }
}

fn ask(seq: i64, sender: &str, ago: i64) -> OpenAsk {
    OpenAsk {
        seq,
        sender: sender.into(),
        text: "SECRET".into(),
        ts: NOW - ago,
        claimed: false,
        outcomes: Vec::new(),
        waiting_on_asker: None,
        room: None,
        moved: None,
        scope: None,
        refs: Vec::new(),
    }
}

#[test]
fn an_old_ask_is_unanswered_until_claimed_or_answered_by_another_member() {
    let mut r = Room {
        asks: vec![ask(7, "al", 901)],
        ..Room::default()
    };
    let found = ["unanswered_ask room=lab ask=#7 member=al age_secs=901"];
    assert_eq!(r.check(), found);
    r.history = vec![msg(8, "al", "answer to #7: mine", 901)];
    assert_eq!(r.check(), found, "the asker's own word does not answer");
    r.history = vec![msg(8, "bo", "answer to #7: yes", 901)];
    assert_eq!(r.check(), Vec::<String>::new());
    r.history.clear();
    r.asks[0].claimed = true;
    assert_eq!(r.check(), Vec::<String>::new());
    r.asks = vec![ask(7, "al", 899)];
    assert_eq!(r.check(), Vec::<String>::new(), "not old enough");
}

#[test]
fn a_room_is_silent_only_with_open_work() {
    let mut r = Room {
        history: vec![msg(1, "al", "x", 1800)],
        ..Room::default()
    };
    assert_eq!(r.check(), Vec::<String>::new());
    r.claims = vec![claim("p", "al")];
    r.members = vec![member("al", 0, None)];
    assert_eq!(r.check(), ["silent_room room=lab silent_secs=1800"]);
}

#[test]
fn a_mention_skips_asks_done_members_and_the_sender() {
    let r = Room {
        members: vec![member("bo", 0, Some("done")), member("al", 0, None)],
        history: vec![
            msg(1, "al", "@bo @al SECRET", 901),
            msg(2, "cy", "answer to #1: @al", 901),
        ],
        ..Room::default()
    };
    assert_eq!(r.check(), Vec::<String>::new());
}

#[test]
fn members_holding_nothing_while_a_part_is_held_are_counted_in_member_seconds() {
    let mut r = working(10);
    r.goal_times = vec![times(600, &[None])];
    r.members.push(member("al", 0, None));
    r.members.push(member("cy", 0, None));
    r.history = vec![
        msg(1, "boss", "goal", 700),
        msg(3, "al", "x", 500),
        msg(4, "cy", "x", 400),
        msg(5, "bo", "x", 10),
    ];
    r.members.push(member("boss", 0, None));
    assert_eq!(
        r.check(),
        ["idle_members room=lab members=2 member_secs=900"]
    );
    r.history[1] = msg(3, "al", "x", 499);
    assert_eq!(r.check(), Vec::<String>::new(), "under the limit");
    r.history[1] = msg(3, "al", "x", 5000);
    r.history[1].seq = 2;
    assert_eq!(
        r.check(),
        ["idle_members room=lab members=2 member_secs=1000"],
        "nobody is idle for longer than the part is held"
    );
    r.claims = vec![claim("p", "al")];
    assert_eq!(r.check(), Vec::<String>::new(), "al holds a claim");
    r.claims.clear();
    r.members[1] = member("al", 0, Some("done"));
    assert_eq!(r.check(), Vec::<String>::new(), "al said done");
    r.goals = vec![goal(&[PartState::Open])];
    assert_eq!(r.check(), Vec::<String>::new(), "no part is held");
}

#[test]
fn more_held_prs_than_the_rooms_cap_is_a_finding() {
    let mut r = Room {
        claims: vec![claim("pr:1", "al"), claim("pr:2", "al"), claim("x", "al")],
        members: vec![member("al", 0, None)],
        pr_cap: Some(1),
        ..Room::default()
    };
    assert_eq!(r.check(), ["pr_cap room=lab open=2 cap=1"]);
    r.pr_cap = Some(2);
    assert_eq!(r.check(), Vec::<String>::new(), "at the cap");
    r.pr_cap = None;
    assert_eq!(r.check(), Vec::<String>::new(), "no cap");
}

/// One canary of a counter (#3073): a room the rule must report and the same room with the fault put right.
struct Canary {
    rule: &'static str,
    broken: Room,
    healthy: Room,
}

/// `make` builds the faulty room; `fix` removes the one fault from another of the same.
fn pair(rule: &'static str, make: impl Fn() -> Room, fix: impl FnOnce(&mut Room)) -> Canary {
    let mut healthy = make();
    fix(&mut healthy);
    Canary {
        rule,
        broken: make(),
        healthy,
    }
}

fn canaries() -> Vec<Canary> {
    let two_parts = || Room {
        goals: vec![goal(&[PartState::Done, PartState::Held("bo".into())])],
        goal_times: vec![times(400, &[Some((100, "al")), None])],
        members: vec![member("bo", 0, None)],
        history: vec![msg(5, "bo", "x", 0)],
        ..Room::default()
    };
    let waiting = || Room {
        goals: vec![goal(&[PartState::Held("bo".into())])],
        goal_times: vec![times(1000, &[None])],
        members: vec![member("bo", 0, None), member("cy", 0, None)],
        history: vec![msg(5, "bo", "x", 0), msg(6, "cy", "x", 1000)],
        ..Room::default()
    };
    vec![
        pair(
            "silent_member",
            || working(1000),
            |r| r.members[0].last_seen = NOW,
        ),
        pair("silent_room", || working(2000), |r| r.history[0].ts = NOW),
        pair(
            "unanswered_ask",
            || Room {
                asks: vec![ask(1, "al", 1000)],
                ..Room::default()
            },
            |r| r.asks[0].ts = NOW,
        ),
        pair(
            "unanswered_mention",
            || Room {
                members: vec![member("bo", 0, None)],
                history: vec![msg(1, "al", "@bo look", 1000)],
                ..Room::default()
            },
            |r| r.history.push(msg(2, "bo", "x", 0)),
        ),
        pair(
            "stale_claim",
            || Room {
                claims: vec![claim("x", "al")],
                members: vec![member("al", 4000, None)],
                ..Room::default()
            },
            |r| r.members[0].last_seen = NOW,
        ),
        pair(
            "pr_cap",
            || Room {
                claims: vec![claim("pr:1", "al"), claim("pr:2", "al")],
                members: vec![member("al", 0, None)],
                pr_cap: Some(1),
                ..Room::default()
            },
            |r| r.pr_cap = Some(2),
        ),
        pair("idle_part", || working(1000), |r| r.history[0].ts = NOW),
        pair("straggler", two_parts, |r| {
            r.goal_times = vec![times(400, &[Some((200, "al")), None])];
        }),
        pair("idle_members", waiting, |r| r.members.truncate(1)),
        pair(
            "status_share",
            || Room {
                messages: 20,
                status: 11,
                ..Room::default()
            },
            |r| r.status = 0,
        ),
    ]
}

#[test]
fn every_counter_fires_on_its_fault_and_not_without_it() {
    for c in canaries() {
        let (broken, healthy) = (c.broken.rules_hit(), c.healthy.rules_hit());
        assert!(
            broken.iter().any(|r| r == c.rule),
            "{}: the fault is not reported: {broken:?}",
            c.rule
        );
        assert!(
            healthy.iter().all(|r| r != c.rule),
            "{}: reported without the fault: {healthy:?}",
            c.rule
        );
    }
}

#[test]
fn no_counter_is_without_a_canary() {
    let printed: std::collections::BTreeSet<&str> = include_str!("../stats_check.rs")
        .split('"')
        .filter_map(|s| s.split_once(" room={").map(|(name, _)| name))
        .filter(|n| !n.is_empty() && n.chars().all(|c| c == '_' || c.is_ascii_lowercase()))
        .collect();
    let covered: std::collections::BTreeSet<&str> = canaries().iter().map(|c| c.rule).collect();
    assert_eq!(printed, covered);
}

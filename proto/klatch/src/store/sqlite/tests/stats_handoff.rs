//! #3061: the critical path of asks and answers in one room's report.
use super::stats_fixture::{NOW, exec, opts};
use super::*;
use crate::domain::{RoomStats, StatsOptions};

fn put(s: &SqliteStore, seq: i64, sender: &str, body: &str, ago: i64, label: &str) {
    exec(
        s,
        &format!(
            "INSERT INTO messages(room,seq,mid,sender,member,body,ts,attribution,label) \
             VALUES('lobby',{seq},'m{seq}','{sender}','{sender}','{body}',{ts},'unattributed','{label}');",
            ts = NOW - ago
        ),
    );
}

fn room_opts() -> StatsOptions {
    StatsOptions {
        room: Some("lobby".into()),
        ..opts()
    }
}

#[test]
fn a_room_report_shows_the_slow_member_on_the_path_and_no_message_text() {
    let s = store();
    put(&s, 1, "lead", "seeking: WORDS-ONE", 600, "public");
    put(&s, 2, "slow", "answer to #1: WORDS-TWO", 100, "public");
    put(&s, 3, "lead", "seeking: sealed one", 90, "secret");
    put(&s, 4, "hidden", "answer to #3: sealed two", 10, "secret");
    exec(
        &s,
        "INSERT INTO policy(key,value,ts) VALUES('sealed:secret','1',0);",
    );
    let usage = s.usage_stats(&room_opts()).unwrap();
    let text = RoomStats::from_usage("lobby", &usage).to_text();
    assert!(
        text.contains("critical path of asks and answers: 500s: lead, slow +500s\n"),
        "{text}"
    );
    assert!(!text.contains("WORDS"), "{text}");
    // the report over every room has no one chain to show
    assert_eq!(s.usage_stats(&opts()).unwrap().handoff, None);
    // the bench reads the one-room report as JSON (`klatch-bench store-stats --room R --json`)
    let json = usage.to_json();
    assert_eq!(
        json["critical_path"],
        serde_json::json!({"seconds": 500, "start": "lead", "links": [{"member": "slow", "seconds": 500}]})
    );
    assert_eq!(
        s.usage_stats(&opts()).unwrap().to_json()["critical_path"],
        serde_json::Value::Null
    );
}

#[test]
fn messages_before_the_window_are_not_on_the_path() {
    let s = store();
    put(&s, 1, "lead", "seeking: old", 600, "public");
    put(&s, 2, "slow", "answer to #1: old", 500, "public");
    let o = StatsOptions {
        since: Some(NOW - 100),
        ..room_opts()
    };
    assert_eq!(s.usage_stats(&o).unwrap().handoff, None);
}

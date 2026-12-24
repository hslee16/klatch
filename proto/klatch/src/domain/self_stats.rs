//! `klatch stats --me` (#3066, tier 1 of #3065): a member reads its own counters so it can notice what it owes. Every
//! number comes from the board and the claims a member can already read; nothing here holds message text, and nothing
//! is about another member (who has read a message is never shown, #2769).

use super::{Board, Claim, mentions, safe_line, secs_between};

/// One claim the member holds: its path (typed by the member, escaped) and the seconds left on the lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfClaim {
    pub path: String,
    pub seconds_left: i64,
    /// Seconds the member has held it (renewals included); none when the store does not know.
    pub held_seconds: Option<i64>,
}

/// A member's own numbers for one room.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelfRoom {
    pub room: String,
    /// Open asks that name the member and that someone else opened, which the member holds no claim on yet.
    pub owed: usize,
    /// Seconds since the oldest of those was asked.
    pub oldest_owed_secs: Option<i64>,
    /// Open asks the member opened.
    pub opened: usize,
    /// The member's live claims.
    pub claims: Vec<SelfClaim>,
}

/// The member `me`'s numbers in the room of `board`, with the live `claims` of that room.
pub fn self_room(me: &str, now: i64, board: &Board, claims: &[Claim]) -> SelfRoom {
    let held = |seq: i64| {
        claims
            .iter()
            .any(|c| c.owner == me && c.path == format!("ask:{seq}"))
    };
    let owed: Vec<&crate::domain::OpenAsk> = board
        .asks
        .iter()
        .filter(|a| a.sender != me && mentions(&a.text, me) && !held(a.seq))
        .collect();
    SelfRoom {
        room: board.room.clone(),
        owed: owed.len(),
        oldest_owed_secs: owed.iter().map(|a| secs_between(now, a.ts)).max(),
        opened: board.asks.iter().filter(|a| a.sender == me).count(),
        claims: claims
            .iter()
            .filter(|c| c.owner == me)
            .map(|c| SelfClaim {
                path: safe_line(&c.path),
                seconds_left: secs_between(c.expires, now),
                held_seconds: c.held(now),
            })
            .collect(),
    }
}

fn minutes(secs: i64) -> String {
    if secs < 90 {
        format!("{secs} s")
    } else {
        format!("{} min", (secs + 30) / 60)
    }
}

/// The text form: one line per room, counts only.
pub fn render_self(rooms: &[SelfRoom]) -> String {
    let mut out = String::new();
    for r in rooms {
        let oldest = r
            .oldest_owed_secs
            .map(|s| format!(" (oldest {})", minutes(s)))
            .unwrap_or_default();
        out.push_str(&format!(
            "[{}] owed {}{oldest}, opened {}, claims held {}\n",
            safe_line(&r.room),
            r.owed,
            r.opened,
            r.claims.len()
        ));
        for c in &r.claims {
            let held = c
                .held_seconds
                .map(|h| format!(", held {h}s"))
                .unwrap_or_default();
            out.push_str(&format!(
                "  claim {}  {}s left{held}\n",
                c.path, c.seconds_left
            ));
        }
    }
    out
}

/// The JSON form: one object, counts only.
pub fn render_self_json(me: &str, rooms: &[SelfRoom]) -> String {
    use super::hook::Escaped;
    let text = |s: &str| format!("{}", Escaped(&safe_line(s)));
    let one = |r: &SelfRoom| {
        let claims: Vec<String> = r
            .claims
            .iter()
            .map(|c| {
                format!(
                    "{{\"path\":\"{}\",\"seconds_left\":{},\"held_seconds\":{}}}",
                    text(&c.path),
                    c.seconds_left,
                    c.held_seconds.map_or("null".to_string(), |h| h.to_string())
                )
            })
            .collect();
        format!(
            "{{\"room\":\"{}\",\"owed\":{},\"oldest_owed_seconds\":{},\"opened\":{},\"claims\":[{}]}}",
            text(&r.room),
            r.owed,
            r.oldest_owed_secs
                .map_or("null".to_string(), |s| s.to_string()),
            r.opened,
            claims.join(",")
        )
    };
    let rooms: Vec<String> = rooms.iter().map(one).collect();
    format!(
        "{{\"member\":\"{}\",\"rooms\":[{}]}}",
        text(me),
        rooms.join(",")
    )
}

/// One line for the briefing when something is owed ("2 asks to you unanswered, oldest 14 min"), else none.
pub fn owed_line(rooms: &[SelfRoom]) -> Option<String> {
    let owed: usize = rooms.iter().map(|r| r.owed).sum();
    let oldest = rooms.iter().filter_map(|r| r.oldest_owed_secs).max()?;
    (owed > 0).then(|| {
        format!(
            "{owed} ask{} to you unanswered, oldest {}",
            if owed == 1 { "" } else { "s" },
            minutes(oldest)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::OpenAsk;

    const NOW: i64 = 10_000;

    fn ask(seq: i64, sender: &str, text: &str, age: i64) -> OpenAsk {
        OpenAsk {
            seq,
            sender: sender.into(),
            text: text.into(),
            ts: NOW - age,
            ..OpenAsk::default()
        }
    }

    fn claim(path: &str, owner: &str, left: i64) -> Claim {
        Claim {
            path: path.into(),
            owner: owner.into(),
            reason: "SECRET reason".into(),
            expires: NOW + left,
            scope: String::new(),
            since: NOW - 300,
        }
    }

    fn board(asks: Vec<OpenAsk>) -> Board {
        Board {
            room: "lobby".into(),
            asks,
            ..Default::default()
        }
    }

    #[test]
    fn an_ask_that_names_me_and_that_i_have_not_taken_is_owed() {
        let b = board(vec![
            ask(7, "bob", "seeking: review: PR 12 @alice", 840),
            ask(8, "bob", "seeking: decision: A or B? @carol", 100),
            ask(
                9,
                "alice",
                "seeking: interface: what does f return? @bob",
                50,
            ),
        ]);
        let r = self_room("alice", NOW, &b, &[]);
        assert_eq!((r.owed, r.oldest_owed_secs), (1, Some(840)), "{r:?}");
        assert_eq!(r.opened, 1, "{r:?}");
    }

    #[test]
    fn an_ask_i_claimed_is_no_longer_owed_and_a_reply_clears_it() {
        let b = board(vec![ask(7, "bob", "seeking: review: PR 12 @alice", 840)]);
        let held = [claim("ask:7", "alice", 60)];
        assert_eq!(self_room("alice", NOW, &b, &held).owed, 0);
        // answered: the ask has left the board
        assert_eq!(self_room("alice", NOW, &board(vec![]), &[]).owed, 0);
    }

    #[test]
    fn only_my_claims_are_listed_with_their_lease_left() {
        let cs = [claim("src/a.rs", "alice", 90), claim("src/b.rs", "bob", 30)];
        let r = self_room("alice", NOW, &board(vec![]), &cs);
        assert_eq!(
            r.claims,
            vec![SelfClaim {
                path: "src/a.rs".into(),
                seconds_left: 90,
                held_seconds: Some(300)
            }]
        );
    }

    #[test]
    fn the_output_holds_no_message_or_claim_text() {
        let b = board(vec![ask(7, "bob", "seeking: SECRET-ASK-TEXT @alice", 840)]);
        let cs = [claim("src/a.rs", "alice", 90)];
        let r = self_room("alice", NOW, &b, &cs);
        let text = render_self(std::slice::from_ref(&r));
        let json = render_self_json("alice", &[r]);
        for out in [&text, &json] {
            assert!(!out.contains("SECRET"), "{out}");
            assert!(
                !out.contains("bob"),
                "another member's name is never shown: {out}"
            );
        }
        assert!(text.contains("owed 1"), "{text}");
        assert!(
            json.contains("\"owed\":1") && json.contains("\"member\":\"alice\""),
            "{json}"
        );
    }

    #[test]
    fn the_briefing_line_names_the_count_and_the_oldest_age_and_is_silent_when_nothing_is_owed() {
        let owed = SelfRoom {
            room: "lobby".into(),
            owed: 2,
            oldest_owed_secs: Some(840),
            ..Default::default()
        };
        assert_eq!(
            owed_line(&[owed]).as_deref(),
            Some("2 asks to you unanswered, oldest 14 min")
        );
        assert_eq!(owed_line(&[SelfRoom::default()]), None);
    }
}

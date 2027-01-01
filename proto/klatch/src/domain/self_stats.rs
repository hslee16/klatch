//! `klatch stats --me` (#3066, tier 1 of #3065): a member reads its own counters so it can notice what it owes. Every
//! number comes from the board, the claims and the messages a member can already read; nothing shown holds message text, and nothing
//! is about another member (who has read a message is never shown, #2769).

use super::{
    ActivityTime, Board, Claim, Message, PartState, SESSION_BUDGET_BYTES, answer_target, mentions,
    safe_line, secs_between, stats_check::open_mention,
};

/// One claim the member holds: its path (typed by the member, escaped) and the seconds left on the lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfClaim {
    pub path: String,
    pub seconds_left: i64,
    /// Seconds the member has held it (renewals included); none when the store does not know.
    pub held_seconds: Option<i64>,
}

/// How many of a room's latest messages [`recent`] is read from.
pub const SELF_LOOK_BACK: usize = 200;

/// What the latest messages of a room say about the member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Recent {
    /// Messages that name the member, outside asks and answers, which it has posted nothing since.
    pub mentions: usize,
    /// Seconds since the oldest of those.
    pub oldest_mention_secs: Option<i64>,
    /// Answers the member gave.
    pub answers: usize,
}

/// `me`'s [`Recent`] numbers out of `history`.
pub fn recent(me: &str, now: i64, history: &[Message]) -> Recent {
    let open: Vec<&Message> = history
        .iter()
        .filter(|m| open_mention(history, m, me))
        .collect();
    Recent {
        mentions: open.len(),
        oldest_mention_secs: open.iter().map(|m| secs_between(now, m.ts)).max(),
        answers: history
            .iter()
            .filter(|m| m.sender == me && answer_target(&m.body).is_some())
            .count(),
    }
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
    /// Goal parts the member holds (#3054).
    pub parts_held: usize,
    /// The member's live messages in the room; none when the store cannot say (the room view lists only the top senders).
    pub posts: Option<i64>,
    /// What the room shows the member as ([`state_word`]); none when it shows no known state.
    pub state: Option<&'static str>,
    /// Mentions and answers; none when the room's messages could not be read.
    pub recent: Option<Recent>,
}

/// The state word of a status: `working`, `idle`, `parked`, `done` or `available`, else none. The member's own words
/// after it are never shown.
pub fn state_word(status: &str) -> Option<&'static str> {
    let first = status.split_whitespace().next()?;
    ["working", "idle", "parked", "done", "available"]
        .into_iter()
        .find(|w| *w == first)
}

/// `me`'s count out of the room view's `top` senders: none when the list is full and `me` is not on it.
pub fn own_posts(me: &str, senders_top: &[(String, i64)], top: usize) -> Option<i64> {
    senders_top
        .iter()
        .find(|(name, _)| name == me)
        .map(|(_, n)| *n)
        .or((senders_top.len() < top).then_some(0))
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
        parts_held: board
            .goals
            .iter()
            .flat_map(|g| &g.parts)
            .filter(|p| matches!(&p.state, PartState::Held(who) if who == me))
            .count(),
        posts: None,
        state: None,
        recent: None,
    }
}

fn minutes(secs: i64) -> String {
    if secs < 90 {
        format!("{secs} s")
    } else {
        format!("{} min", (secs + 30) / 60)
    }
}

fn recent_words(r: Recent) -> String {
    let oldest = r
        .oldest_mention_secs
        .map(|s| format!(" (oldest {})", minutes(s)))
        .unwrap_or_default();
    format!(
        ", mentions unanswered {}{oldest}, answers {}",
        r.mentions, r.answers
    )
}

/// A member's own numbers as the gateway counted them, ready to print either way.
#[derive(Debug)]
pub struct SelfReport {
    pub member: String,
    pub rooms: Vec<SelfRoom>,
    pub hook_bytes: Option<u64>,
    pub time: Option<ActivityTime>,
}

impl SelfReport {
    pub fn to_text(&self) -> String {
        render_self(&self.rooms, self.hook_bytes, self.time)
    }

    pub fn to_json(&self) -> String {
        render_self_json(&self.member, &self.rooms, self.hook_bytes, self.time)
    }
}

/// The text form: one line per room, counts only, then what this session's hooks have printed (`hook_bytes`).
pub fn render_self(
    rooms: &[SelfRoom],
    hook_bytes: Option<u64>,
    time: Option<ActivityTime>,
) -> String {
    let mut out = String::new();
    for r in rooms {
        let oldest = r
            .oldest_owed_secs
            .map(|s| format!(" (oldest {})", minutes(s)))
            .unwrap_or_default();
        let posts = r.posts.map(|n| format!(", posts {n}")).unwrap_or_default();
        let state = r.state.map(|s| format!(", shown {s}")).unwrap_or_default();
        let recent = r.recent.map(recent_words).unwrap_or_default();
        out.push_str(&format!(
            "[{}] owed {}{oldest}, opened {}, claims held {}, parts held {}{posts}{state}{recent}\n",
            safe_line(&r.room),
            r.owed,
            r.opened,
            r.claims.len(),
            r.parts_held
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
    if let Some(used) = hook_bytes {
        out.push_str(&format!(
            "hook bytes this session: {used} of {SESSION_BUDGET_BYTES}\n"
        ));
    }
    match time {
        Some(t) => out.push_str(&format!(
            "time so far: in turns {}, between turns {}, tool calls {}, compactions {}\n",
            minutes(t.in_turn_secs as i64),
            minutes(t.between_turns_secs as i64),
            t.tool_calls,
            t.compactions
        )),
        None => out.push_str("time: not measured (it needs klatch's hooks, Stop included)\n"),
    }
    out
}

/// The JSON form: one object, counts only.
pub fn render_self_json(
    me: &str,
    rooms: &[SelfRoom],
    hook_bytes: Option<u64>,
    time: Option<ActivityTime>,
) -> String {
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
            "{{\"room\":\"{}\",\"owed\":{},\"oldest_owed_seconds\":{},\"opened\":{},\"claims\":[{}],\"parts_held\":{},\"posts\":{},\"state\":{},\"mentions\":{},\"oldest_mention_seconds\":{},\"answers\":{}}}",
            text(&r.room),
            r.owed,
            r.oldest_owed_secs
                .map_or("null".to_string(), |s| s.to_string()),
            r.opened,
            claims.join(","),
            r.parts_held,
            r.posts.map_or("null".to_string(), |n| n.to_string()),
            r.state.map_or("null".to_string(), |s| format!("\"{s}\"")),
            r.recent
                .map_or("null".to_string(), |x| x.mentions.to_string()),
            r.recent
                .and_then(|x| x.oldest_mention_secs)
                .map_or("null".to_string(), |s| s.to_string()),
            r.recent
                .map_or("null".to_string(), |x| x.answers.to_string())
        )
    };
    let rooms: Vec<String> = rooms.iter().map(one).collect();
    format!(
        "{{\"member\":\"{}\",\"rooms\":[{}],\"hook_bytes\":{},\"time\":{}}}",
        text(me),
        rooms.join(","),
        hook_bytes.map_or("null".to_string(), |used| format!(
            "{{\"used\":{used},\"budget\":{SESSION_BUDGET_BYTES}}}"
        )),
        time.map_or("null".to_string(), |t| format!(
            "{{\"in_turn_secs\":{},\"between_turns_secs\":{},\"tool_calls\":{},\"compactions\":{}}}",
            t.in_turn_secs, t.between_turns_secs, t.tool_calls, t.compactions
        ))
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
        let text = render_self(std::slice::from_ref(&r), Some(5), None);
        let json = render_self_json("alice", &[r], Some(5), None);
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
    fn a_state_is_one_of_the_known_words_and_never_the_members_own_text() {
        assert_eq!(state_word("working (auto)"), Some("working"));
        assert_eq!(state_word("idle (auto)"), Some("idle"));
        assert_eq!(state_word("done"), Some("done"));
        assert_eq!(state_word("SECRET words"), None);
        assert_eq!(state_word(""), None);
    }

    #[test]
    fn a_member_off_a_full_top_list_has_no_post_count_rather_than_zero() {
        let top = [("bob".to_string(), 3)];
        assert_eq!(own_posts("bob", &top, 1), Some(3));
        assert_eq!(own_posts("alice", &top, 2), Some(0));
        assert_eq!(own_posts("alice", &top, 1), None);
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

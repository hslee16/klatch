//! The room tier of the stats (#3058): what a member of a room may read about that room. It is a narrowed view of the
//! same `UsageStats` the human roll-up (`klatch admin stats --room`) builds, so the two cannot drift: every number here
//! is copied from there, and nothing else is read. Counts and member names only, never message text, ask text, a claim
//! reason or note, a label or a payload. A member can already read every message of its room, so the rule is
//! membership, which the gateway checks before the store is asked.

use super::UsageStats;
use std::fmt::Write;

/// How many senders the room view lists, most messages first.
pub const ROOM_STATS_TOP: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomStats {
    pub room: String,
    /// The moment the numbers were taken.
    pub now: i64,
    /// Live messages of the room, and how many of them are under a sealed label (counted, never opened).
    pub messages: i64,
    pub sealed: i64,
    /// Distinct senders of those messages.
    pub senders: i64,
    /// Messages by UTC day, oldest first.
    pub days: Vec<(String, i64)>,
    /// Senders of the room, most messages first.
    pub senders_top: Vec<(String, i64)>,
    pub asks_created: i64,
    pub asks_answered: i64,
    pub asks_closed: i64,
    /// Seconds from an ask to its first answer by someone else, median; none with no answers.
    pub first_answer_median: Option<i64>,
    /// Asks reopened by their asker, and asks closed `unresolved` (#3257).
    pub asks_reopened: i64,
    pub asks_unresolved: i64,
    /// Messages that are status lines (`STATUS_LINE_WORDS`), out of the unsealed messages.
    pub status_messages: i64,
    /// Claim leases that ran out while held, and the median seconds a claim was held.
    pub leases_expired: i64,
    pub hold_median: Option<i64>,
    /// Claims whose holder said `finished:`, and the median seconds from the claim to it.
    pub finishes: i64,
    pub finish_median: Option<i64>,
    /// Goals of 3 or more parts, and those of them shaped as a pipeline (#3070).
    pub goals_counted: i64,
    pub goals_pipeline: i64,
    /// Members who joined the room, and those of them who never posted in it.
    pub members: i64,
    pub never_posted: i64,
    /// Claims held now.
    pub claims_live: i64,
    /// The room's cap on open PRs, when its owner set one (#3062).
    pub pr_cap: Option<i64>,
    /// Asks each member opened, and asks each member gave an answer to (another's ask, counted once), most first.
    pub asks_opened_by: Vec<(String, i64)>,
    pub answers_given_by: Vec<(String, i64)>,
    /// `@name`s of a member in another's unsealed message, and those the member named posted after.
    pub mentions: i64,
    pub mentions_replied: i64,
    /// Asks klatch routed to a member, once for each member, and those that member answered.
    pub routed: i64,
    pub routed_answered: i64,
    /// Members who posted and whose read cursor never moved.
    pub never_read: i64,
    /// The critical path of asks and answers (#3061), when anyone answered another's ask.
    pub handoff: Option<super::HandoffChain>,
}

impl RoomStats {
    /// The room's numbers out of a report made for that room alone (`StatsOptions::room` set). Nothing outside the room is
    /// copied; a report that is not for this room gives zeros, never another room's numbers.
    pub fn from_usage(room: &str, u: &UsageStats) -> Self {
        let here = u.rooms.iter().find(|r| r.room == room);
        RoomStats {
            room: room.to_string(),
            now: u.now,
            messages: here.map_or(0, |r| r.messages),
            sealed: here.map_or(0, |r| r.sealed),
            senders: here.map_or(0, |r| r.senders),
            days: if u.room.as_deref() == Some(room) {
                u.days.clone()
            } else {
                Vec::new()
            },
            senders_top: u.senders_top.clone(),
            asks_created: u.asks.created,
            asks_answered: u.asks.answered,
            asks_closed: u.asks.closed,
            first_answer_median: u.asks.first_answer_median,
            asks_reopened: u.asks.reopened,
            asks_unresolved: u.asks.unresolved,
            status_messages: u.status_messages,
            leases_expired: u.claims.history.expired.iter().map(|(_, n)| n).sum(),
            hold_median: u.claims.history.hold_median,
            finishes: u.claims.history.finishes,
            finish_median: u.claims.history.finish_median,
            goals_counted: u.goals.counted,
            goals_pipeline: u.goals.pipeline,
            members: u.members.joined,
            never_posted: u.members.never_posted,
            claims_live: u.claims.live.iter().map(|(_, n)| n).sum(),
            pr_cap: None,
            asks_opened_by: u.asks.opened_by.clone(),
            answers_given_by: u.asks.answered_by.clone(),
            mentions: u.mentions.made,
            mentions_replied: u.mentions.replied,
            routed: u.asks.routed,
            routed_answered: u.asks.routed_answered,
            never_read: u.members.never_read,
            handoff: u.handoff.clone(),
        }
    }

    /// Plain text, one fact a line.
    pub fn to_text(&self) -> String {
        let mut o = String::new();
        let put =
            |o: &mut String, a: std::fmt::Arguments| o.write_fmt(a).expect("writing to a String");
        put(
            &mut o,
            format_args!("room {} (counts only, no message text)\n", self.room),
        );
        put(
            &mut o,
            format_args!(
                "messages: {} ({} sealed), from {} senders\n",
                self.messages, self.sealed, self.senders
            ),
        );
        put(
            &mut o,
            format_args!(
                "members: {} ({} never posted, {} posted and never read)\n",
                self.members, self.never_posted, self.never_read
            ),
        );
        put(
            &mut o,
            format_args!(
                "asks: {} opened, {} answered, {} closed\n",
                self.asks_created, self.asks_answered, self.asks_closed
            ),
        );
        put(
            &mut o,
            format_args!(
                "asks reopened: {}, closed unresolved: {}\n",
                self.asks_reopened, self.asks_unresolved
            ),
        );
        put(
            &mut o,
            format_args!(
                "mentions: {}, followed by a post of the member named: {}\n",
                self.mentions, self.mentions_replied
            ),
        );
        if self.routed > 0 {
            put(
                &mut o,
                format_args!(
                    "asks routed to a member: {}, answered by that member: {}\n",
                    self.routed, self.routed_answered
                ),
            );
        }
        put(
            &mut o,
            format_args!(
                "status lines: {} of {} unsealed messages\n",
                self.status_messages,
                self.messages - self.sealed
            ),
        );
        if let Some(m) = self.first_answer_median {
            put(&mut o, format_args!("first answer, median: {m}s\n"));
        }
        put(
            &mut o,
            format_args!("claims held now: {}\n", self.claims_live),
        );
        put(
            &mut o,
            format_args!("leases that ran out while held: {}\n", self.leases_expired),
        );
        if let Some(m) = self.hold_median {
            put(&mut o, format_args!("claim held, median: {m}s\n"));
        }
        if let Some(m) = self.finish_median {
            put(
                &mut o,
                format_args!("claim to finished, median: {m}s over {}\n", self.finishes),
            );
        }
        if self.goals_counted > 0 {
            put(
                &mut o,
                format_args!(
                    "goals of 3 or more parts: {}, pipeline-shaped: {}\n",
                    self.goals_counted, self.goals_pipeline
                ),
            );
        }
        if let Some(c) = &self.handoff {
            put(&mut o, format_args!("{}\n", c.line()));
        }
        if !self.senders_top.is_empty() {
            o.push_str("posts by sender:\n");
            for (name, n) in &self.senders_top {
                put(&mut o, format_args!("  {name}: {n}\n"));
            }
        }
        for (title, rows) in [
            ("asks opened by member", &self.asks_opened_by),
            ("asks answered by member", &self.answers_given_by),
        ] {
            if !rows.is_empty() {
                put(&mut o, format_args!("{title}:\n"));
                for (name, n) in rows {
                    put(&mut o, format_args!("  {name}: {n}\n"));
                }
            }
        }
        if !self.days.is_empty() {
            o.push_str("messages by day:\n");
            for (day, n) in &self.days {
                put(&mut o, format_args!("  {day}: {n}\n"));
            }
        }
        o
    }

    #[cfg(feature = "client")]
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        let by = |rows: &[(String, i64)]| {
            rows.iter()
                .map(|(member, n)| json!({"member": member, "asks": n}))
                .collect::<Vec<_>>()
        };
        json!({
            "asks_opened_by": by(&self.asks_opened_by),
            "answers_given_by": by(&self.answers_given_by),
            "mentions": {"made": self.mentions, "replied": self.mentions_replied},
            "routed": {"made": self.routed, "answered": self.routed_answered},
            "never_read": self.never_read,
            "critical_path": self.handoff.as_ref().map(|c| json!({
                "seconds": c.seconds,
                "start": c.start,
                "links": c.links.iter().map(|(member, s)| json!({"member": member, "seconds": s})).collect::<Vec<_>>(),
            })),
            "room": self.room,
            "now": self.now,
            "now_day": super::day_of(self.now),
            "messages": self.messages,
            "sealed": self.sealed,
            "senders": self.senders,
            "days": self.days.iter().map(|(d, n)| json!({"day": d, "messages": n})).collect::<Vec<_>>(),
            "senders_top": self.senders_top.iter().map(|(s, n)| json!({"sender": s, "messages": n})).collect::<Vec<_>>(),
            "asks": {
                "created": self.asks_created,
                "answered": self.asks_answered,
                "closed": self.asks_closed,
                "first_answer_median": self.first_answer_median,
                "reopened": self.asks_reopened,
                "unresolved": self.asks_unresolved,
            },
            "goals": {"counted": self.goals_counted, "pipeline": self.goals_pipeline},
            "members": self.members,
            "never_posted": self.never_posted,
            "claims_live": self.claims_live,
            "status_messages": self.status_messages,
            "leases_expired": self.leases_expired,
            "hold_median": self.hold_median,
            "finishes": self.finishes,
            "finish_median": self.finish_median,
        })
    }
}

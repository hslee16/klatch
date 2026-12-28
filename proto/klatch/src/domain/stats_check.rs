//! `klatch stats --check` (#3068): a closed set of rules over what a member can already read, one line per finding. A
//! line holds a rule, a room, member names and numbers, never a message, a claimed path or a goal's words.

use crate::domain::{
    Claim, Goal, GoalTimes, MemberInfo, Message, OpenAsk, PartState, helper_word_target, is_ask,
    mentions,
};
use std::collections::BTreeSet;

/// Declares the thresholds once: the fields, their defaults, the keys a rules file may set and the printed form.
macro_rules! rules {
    ($($(#[$doc:meta])* $key:ident = $default:expr;)*) => {
        /// The thresholds. Every one is a whole number; the set of keys is closed.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct CheckRules { $($(#[$doc])* pub $key: i64,)* }

        impl Default for CheckRules {
            fn default() -> Self { CheckRules { $($key: $default,)* } }
        }

        impl CheckRules {
            fn set(&mut self, key: &str, value: i64) -> bool {
                match key {
                    $(stringify!($key) => self.$key = value,)*
                    _ => return false,
                }
                true
            }

            /// The thresholds in force, on one line.
            pub fn to_line(&self) -> String {
                [$(format!("{}={}", stringify!($key), self.$key),)*].join(" ")
            }
        }
    };
}

rules! {
    /// A member that took part since a goal was posted, unseen this long while the goal is open.
    silent_member_secs = 900;
    /// A room with open work and no message this long.
    silent_room_secs = 1800;
    /// An ask nobody claimed or answered, or a mention its member has not followed, this old.
    unanswered_secs = 900;
    /// A claim whose holder is unseen this long (the stale claim of `coordinator-check`).
    holder_unseen_secs = 3600;
    /// A part whose holder has posted nothing this long.
    part_idle_secs = 900;
    /// A held part open this many times the median of the done parts of its goal.
    straggler_factor = 3;
    /// Status lines as a percentage of a room's messages.
    status_share_pct = 50;
    /// The member-seconds members holding nothing have waited while a part is held, summed.
    idle_member_secs = 900;
}

/// Shares of fewer messages than this say nothing.
const SHARE_MIN_MESSAGES: i64 = 20;
/// No part is a straggler before it has been open this long, however short its siblings were.
const STRAGGLER_MIN_SECS: i64 = 60;

impl CheckRules {
    /// A rules file: `key = number` lines, blank lines and `#` comments. Nothing in it is run.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut out = CheckRules::default();
        let mut seen = BTreeSet::new();
        for (at, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = |why: &str| format!("rules line {}: {why}", at + 1);
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| bad("not `key = number`"))?;
            let (key, value) = (key.trim(), value.trim());
            let value = value
                .parse::<u32>()
                .map_err(|_| bad("the value is not a whole number"))?;
            if !out.set(key, i64::from(value)) {
                return Err(bad("unknown key"));
            }
            if !seen.insert(key.to_string()) {
                return Err(bad("the key is set twice"));
            }
        }
        Ok(out)
    }
}

/// One room as a member of it sees it.
pub struct CheckRoom<'a> {
    pub room: &'a str,
    pub asks: &'a [OpenAsk],
    pub goals: &'a [Goal],
    pub goal_times: &'a [GoalTimes],
    pub claims: &'a [Claim],
    pub members: &'a [MemberInfo],
    /// The newest messages of the room.
    pub history: &'a [Message],
    pub messages: i64,
    pub status_messages: i64,
    /// The room's cap on open PRs, when it has one.
    pub pr_cap: Option<i64>,
}

/// The findings of one room, rule by rule in a fixed order.
pub fn check_room(r: &CheckRoom, rules: &CheckRules, now: i64) -> Vec<String> {
    let look = Look { r, rules, now };
    let open_goals: Vec<&Goal> = r
        .goals
        .iter()
        .filter(|g| g.parts.iter().any(|p| p.state != PartState::Done))
        .collect();
    let mut out = Vec::new();
    look.silent_members(&open_goals, &mut out);
    look.silent_room(&open_goals, &mut out);
    look.unanswered_asks(&mut out);
    look.unanswered_mentions(&mut out);
    look.stale_claims(&mut out);
    look.over_pr_cap(&mut out);
    look.goal_parts(&open_goals, &mut out);
    look.idle_members(&open_goals, &mut out);
    look.status_share(&mut out);
    out
}

fn said_done(m: &MemberInfo) -> bool {
    m.status.as_deref().is_some_and(|s| s.trim() == "done")
}

/// Only a numbered claim is named: a path is a member's own words.
fn claim_name(path: &str) -> String {
    match path.split_once(':') {
        Some((kind @ ("ask" | "pr" | "ticket"), n)) if n.parse::<u64>().is_ok() => {
            format!("{kind}:{n}")
        }
        _ => "path".to_string(),
    }
}

/// One room, the thresholds and the time of the check: each rule is a method.
struct Look<'a> {
    r: &'a CheckRoom<'a>,
    rules: &'a CheckRules,
    now: i64,
}

impl Look<'_> {
    fn age(&self, ts: i64) -> i64 {
        self.now.saturating_sub(ts).max(0)
    }

    /// Done, or parked until a time that has not passed.
    fn away(&self, m: &MemberInfo) -> bool {
        said_done(m) || m.parked.as_ref().is_some_and(|p| p.holds(self.now))
    }

    fn member(&self, name: &str) -> Option<&MemberInfo> {
        self.r.members.iter().find(|m| m.name == name)
    }

    fn silent_members(&self, open_goals: &[&Goal], out: &mut Vec<String>) {
        let Some(since) = open_goals.iter().map(|g| g.seq).min() else {
            return;
        };
        for m in self.r.members {
            let took_part = self
                .r
                .history
                .iter()
                .any(|x| x.seq >= since && x.sender == m.name);
            let secs = self.age(m.last_seen);
            if took_part && !self.away(m) && secs >= self.rules.silent_member_secs {
                out.push(format!(
                    "silent_member room={} member={} silent_secs={secs}",
                    self.r.room, m.name
                ));
            }
        }
    }

    fn silent_room(&self, open_goals: &[&Goal], out: &mut Vec<String>) {
        let open_work =
            !open_goals.is_empty() || !self.r.asks.is_empty() || !self.r.claims.is_empty();
        let Some(last) = self.r.history.iter().map(|m| m.ts).max() else {
            return;
        };
        let secs = self.age(last);
        if open_work && secs >= self.rules.silent_room_secs {
            out.push(format!(
                "silent_room room={} silent_secs={secs}",
                self.r.room
            ));
        }
    }

    /// Another member said an answer word for the ask.
    fn answered(&self, a: &OpenAsk) -> bool {
        self.r
            .history
            .iter()
            .any(|m| m.sender != a.sender && helper_word_target(&m.body) == Some(a.seq))
    }

    fn unanswered_asks(&self, out: &mut Vec<String>) {
        for a in self.r.asks {
            let secs = self.age(a.ts);
            let waits_for_a_helper = !a.claimed && a.waiting_on_asker.is_none();
            if waits_for_a_helper && !self.answered(a) && secs >= self.rules.unanswered_secs {
                out.push(format!(
                    "unanswered_ask room={} ask=#{} member={} age_secs={secs}",
                    self.r.room, a.seq, a.sender
                ));
            }
        }
    }

    /// `who` is still working and owes `m` a word ([`open_mention`]).
    fn owes_a_word(&self, who: &MemberInfo, m: &Message) -> bool {
        !said_done(who) && open_mention(self.r.history, m, &who.name)
    }

    fn unanswered_mentions(&self, out: &mut Vec<String>) {
        for m in self.r.history {
            let secs = self.age(m.ts);
            if secs < self.rules.unanswered_secs {
                continue;
            }
            for who in self.r.members.iter().filter(|who| self.owes_a_word(who, m)) {
                out.push(format!(
                    "unanswered_mention room={} member={} message=#{} age_secs={secs}",
                    self.r.room, who.name, m.seq
                ));
            }
        }
    }

    fn stale_claims(&self, out: &mut Vec<String>) {
        for c in self.r.claims {
            let unseen = self.member(&c.owner).map(|m| self.age(m.last_seen));
            if unseen.is_some_and(|secs| secs < self.rules.holder_unseen_secs) {
                continue;
            }
            let secs = unseen.map_or("not_listed".to_string(), |s| s.to_string());
            out.push(format!(
                "stale_claim room={} member={} claim={} unseen_secs={secs}",
                self.r.room,
                c.owner,
                claim_name(&c.path)
            ));
        }
    }

    /// Live `pr:` claims above the room's cap, counted as the cap counts them: a cap lowered under them.
    fn over_pr_cap(&self, out: &mut Vec<String>) {
        let Some(cap) = self.r.pr_cap else {
            return;
        };
        let held: BTreeSet<&str> = self
            .r
            .claims
            .iter()
            .map(|c| c.path.as_str())
            .filter(|p| p.starts_with("pr:"))
            .collect();
        let open = i64::try_from(held.len()).unwrap_or(i64::MAX);
        if open > cap {
            out.push(format!("pr_cap room={} open={open} cap={cap}", self.r.room));
        }
    }

    /// While a part is held: what the members that took part and hold nothing have waited, summed. Each counts from its
    /// last message, and from no earlier than the oldest held part could start. The goal's poster is left out.
    fn idle_members(&self, open_goals: &[&Goal], out: &mut Vec<String>) {
        let mut holders = BTreeSet::new();
        let mut held_for = 0;
        for g in open_goals {
            let times = self.r.goal_times.iter().find(|t| t.seq == g.seq);
            for p in &g.parts {
                let PartState::Held(holder) = &p.state else {
                    continue;
                };
                holders.insert(holder.as_str());
                if let Some(t) = times.and_then(|t| t.parts.iter().find(|x| x.seq == p.seq)) {
                    held_for = held_for.max(self.age(start_of(t.after, t.posted, times)));
                }
            }
        }
        let Some(since) = open_goals.iter().map(|g| g.seq).min() else {
            return;
        };
        let posted_a_goal = |name: &str| {
            let mut log = self.r.history.iter();
            log.any(|x| x.sender == name && open_goals.iter().any(|g| g.seq == x.seq))
        };
        let (mut members, mut member_secs) = (0, 0i64);
        for m in self.r.members {
            let holds = holders.contains(m.name.as_str())
                || self.r.claims.iter().any(|c| c.owner == m.name);
            let said = self
                .r
                .history
                .iter()
                .filter(|x| x.seq >= since && x.sender == m.name)
                .map(|x| x.ts)
                .max();
            let Some(said) = said else {
                continue;
            };
            if holds || held_for == 0 || self.away(m) || posted_a_goal(&m.name) {
                continue;
            }
            members += 1;
            member_secs = member_secs.saturating_add(self.age(said).min(held_for));
        }
        if members > 0 && member_secs >= self.rules.idle_member_secs {
            out.push(format!(
                "idle_members room={} members={members} member_secs={member_secs}",
                self.r.room
            ));
        }
    }

    /// The held parts of the open goals: idle holders and stragglers.
    fn goal_parts(&self, open_goals: &[&Goal], out: &mut Vec<String>) {
        for g in open_goals {
            let times = self.r.goal_times.iter().find(|t| t.seq == g.seq);
            let finished = finished_parts(times);
            for p in &g.parts {
                let PartState::Held(holder) = &p.state else {
                    continue;
                };
                let Some(t) = times.and_then(|t| t.parts.iter().find(|x| x.seq == p.seq)) else {
                    continue;
                };
                let held = HeldPart {
                    seq: p.seq,
                    holder,
                    start: start_of(t.after, t.posted, times),
                };
                self.idle_part(&held, out);
                self.straggler(&held, &finished, out);
            }
        }
    }

    fn idle_part(&self, p: &HeldPart, out: &mut Vec<String>) {
        let said = self
            .r
            .history
            .iter()
            .filter(|m| m.sender == p.holder)
            .map(|m| m.ts)
            .max();
        let idle = self.age(said.map_or(p.start, |ts| ts.max(p.start)));
        if idle >= self.rules.part_idle_secs && !self.member(p.holder).is_some_and(|m| self.away(m))
        {
            out.push(format!(
                "idle_part room={} part=#{} member={} idle_secs={idle}",
                self.r.room, p.seq, p.holder
            ));
        }
    }

    /// Open far longer than the median of its goal's done parts, at least one of them another member's.
    fn straggler(&self, p: &HeldPart, finished: &[(i64, &str)], out: &mut Vec<String>) {
        let Some(&(median, _)) = finished.get(finished.len() / 2) else {
            return;
        };
        let open = self.age(p.start);
        let others = finished.iter().any(|(_, who)| *who != p.holder);
        let slow =
            open >= STRAGGLER_MIN_SECS && open > median.saturating_mul(self.rules.straggler_factor);
        if others && slow {
            out.push(format!(
                "straggler room={} part=#{} member={} open_secs={open} median_secs={median}",
                self.r.room, p.seq, p.holder
            ));
        }
    }

    fn status_share(&self, out: &mut Vec<String>) {
        if self.r.messages < SHARE_MIN_MESSAGES {
            return;
        }
        let pct = self.r.status_messages.saturating_mul(100) / self.r.messages;
        if pct > self.rules.status_share_pct {
            out.push(format!(
                "status_share room={} status_messages={} messages={} pct={pct}",
                self.r.room, self.r.status_messages, self.r.messages
            ));
        }
    }
}

/// A part someone holds and when it could start.
struct HeldPart<'a> {
    seq: i64,
    holder: &'a str,
    start: i64,
}

/// How long each done part of a goal took and who did it, shortest first.
fn finished_parts(times: Option<&GoalTimes>) -> Vec<(i64, &str)> {
    let mut finished: Vec<(i64, &str)> = times
        .iter()
        .flat_map(|t| &t.parts)
        .filter_map(|p| {
            let (at, who) = p.done.as_ref()?;
            let start = start_of(p.after, p.posted, times);
            Some((at.saturating_sub(start), who.as_str()))
        })
        .collect();
    finished.sort_unstable();
    finished
}

/// When a part could start: when it was posted, or when the part it comes after was done if that is later.
fn start_of(after: Option<i64>, posted: i64, times: Option<&GoalTimes>) -> i64 {
    after
        .and_then(|a| times?.parts.iter().find(|p| p.seq == a)?.done.as_ref())
        .map_or(posted, |(at, _)| posted.max(*at))
}

#[cfg(test)]
mod tests;

/// `name` is named in `m`, which another member posted, and `name` has posted nothing in `history` since. An ask and an
/// answer word are not mentions here: an ask has its own count, and an answer needs no reply.
pub(super) fn open_mention(history: &[Message], m: &Message, name: &str) -> bool {
    m.sender != name
        && !is_ask(&m.body)
        && helper_word_target(&m.body).is_none()
        && mentions(&m.body, name)
        && !history.iter().any(|x| x.seq > m.seq && x.sender == name)
}

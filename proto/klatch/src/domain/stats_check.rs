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
}

/// The findings of one room, rule by rule in a fixed order.
pub fn check_room(r: &CheckRoom, rules: &CheckRules, now: i64) -> Vec<String> {
    let mut out = Vec::new();
    let room = r.room;
    let age = |ts: i64| now.saturating_sub(ts).max(0);
    let done = |m: &MemberInfo| m.status.as_deref().is_some_and(|s| s.trim() == "done");
    let away = |m: &MemberInfo| done(m) || m.parked.as_ref().is_some_and(|p| p.holds(now));
    let member = |name: &str| r.members.iter().find(|m| m.name == name);
    let open_goals: Vec<&Goal> = r
        .goals
        .iter()
        .filter(|g| g.parts.iter().any(|p| p.state != PartState::Done))
        .collect();

    if let Some(since) = open_goals.iter().map(|g| g.seq).min() {
        for m in r.members {
            let took_part = r
                .history
                .iter()
                .any(|x| x.seq >= since && x.sender == m.name);
            let secs = age(m.last_seen);
            if took_part && !away(m) && secs >= rules.silent_member_secs {
                out.push(format!(
                    "silent_member room={room} member={} silent_secs={secs}",
                    m.name
                ));
            }
        }
    }

    let open_work = !open_goals.is_empty() || !r.asks.is_empty() || !r.claims.is_empty();
    if let Some(last) = r.history.iter().map(|m| m.ts).max() {
        let secs = age(last);
        if open_work && secs >= rules.silent_room_secs {
            out.push(format!("silent_room room={room} silent_secs={secs}"));
        }
    }

    for a in r.asks {
        let secs = age(a.ts);
        let answered = r
            .history
            .iter()
            .any(|m| m.sender != a.sender && helper_word_target(&m.body) == Some(a.seq));
        if !a.claimed && a.waiting_on_asker.is_none() && !answered && secs >= rules.unanswered_secs
        {
            out.push(format!(
                "unanswered_ask room={room} ask=#{} member={} age_secs={secs}",
                a.seq, a.sender
            ));
        }
    }

    for m in r.history {
        let secs = age(m.ts);
        if secs < rules.unanswered_secs || is_ask(&m.body) || helper_word_target(&m.body).is_some()
        {
            continue;
        }
        for who in r.members {
            let followed = r
                .history
                .iter()
                .any(|x| x.seq > m.seq && x.sender == who.name);
            if who.name != m.sender && !done(who) && !followed && mentions(&m.body, &who.name) {
                out.push(format!(
                    "unanswered_mention room={room} member={} message=#{} age_secs={secs}",
                    who.name, m.seq
                ));
            }
        }
    }

    for c in r.claims {
        // only a numbered claim is named: a path is a member's own words
        let what = match c.path.split_once(':') {
            Some((kind @ ("ask" | "pr" | "ticket"), n)) if n.parse::<u64>().is_ok() => {
                format!("{kind}:{n}")
            }
            _ => "path".to_string(),
        };
        let unseen = member(&c.owner).map(|m| age(m.last_seen));
        if unseen.is_none_or(|secs| secs >= rules.holder_unseen_secs) {
            let secs = unseen.map_or("not_listed".to_string(), |s| s.to_string());
            out.push(format!(
                "stale_claim room={room} member={} claim={what} unseen_secs={secs}",
                c.owner
            ));
        }
    }

    for g in &open_goals {
        let times = r.goal_times.iter().find(|t| t.seq == g.seq);
        let mut finished: Vec<(i64, &str)> = times
            .iter()
            .flat_map(|t| &t.parts)
            .filter_map(|p| {
                let (at, who) = p.done.as_ref()?;
                Some((
                    at.saturating_sub(start_of(p.after, p.posted, times)),
                    who.as_str(),
                ))
            })
            .collect();
        finished.sort_unstable();
        let median = finished.get(finished.len() / 2).map(|(secs, _)| *secs);
        for p in &g.parts {
            let PartState::Held(holder) = &p.state else {
                continue;
            };
            let Some(t) = times.and_then(|t| t.parts.iter().find(|x| x.seq == p.seq)) else {
                continue;
            };
            let start = start_of(t.after, t.posted, times);
            let said = r
                .history
                .iter()
                .filter(|m| m.sender == *holder)
                .map(|m| m.ts)
                .max();
            let idle = age(said.map_or(start, |ts| ts.max(start)));
            if idle >= rules.part_idle_secs && !member(holder).is_some_and(away) {
                out.push(format!(
                    "idle_part room={room} part=#{} member={holder} idle_secs={idle}",
                    p.seq
                ));
            }
            let open = age(start);
            let others = finished.iter().any(|(_, who)| who != holder);
            if let Some(median) = median
                && others
                && open >= STRAGGLER_MIN_SECS
                && open > median.saturating_mul(rules.straggler_factor)
            {
                out.push(format!(
                    "straggler room={room} part=#{} member={holder} open_secs={open} median_secs={median}",
                    p.seq
                ));
            }
        }
    }

    if r.messages >= SHARE_MIN_MESSAGES {
        let pct = r.status_messages.saturating_mul(100) / r.messages;
        if pct > rules.status_share_pct {
            out.push(format!(
                "status_share room={room} status_messages={} messages={} pct={pct}",
                r.status_messages, r.messages
            ));
        }
    }
    out
}

/// When a part could start: when it was posted, or when the part it comes after was done if that is later.
fn start_of(after: Option<i64>, posted: i64, times: Option<&GoalTimes>) -> i64 {
    after
        .and_then(|a| times?.parts.iter().find(|p| p.seq == a)?.done.as_ref())
        .map_or(posted, |(at, _)| posted.max(*at))
}

#[cfg(test)]
mod tests;

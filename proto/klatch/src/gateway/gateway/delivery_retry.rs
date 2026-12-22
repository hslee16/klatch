//! The retry driver of internal delivery tracking (#2769). Once in a while (any hook, and the wake watcher's loop) it
//! looks at the recent messages that qualify, folds each recipient's state from the store's cursors, asks the pure
//! `delivery::next_step` what is due, and does it: writes the attempt row first (so a rung falls due exactly once, even
//! when two checks run together) and then calls the wake path. The path is a port, so a test records calls and starts
//! nothing. Nothing here shows a receipt: the sender hears once, at the end of the ladder, in a fixed line.

use super::*;
use crate::domain::delivery::{
    AttemptRow, CLOSING_ATTEMPT, Closed, Cursors, Facts, Input, PRUNE_AFTER_SECS, Path,
    RETRY_RUNG_SECS, SETTLING_PREFIXES, Step, TRACK_EXPIRY_SECS, TrackKind, WAKE_SPACING_SECS,
    fold, next_step, pair_full, parse_resolved, reply_target, resolution_line, resolved_outcome,
    settled, still_unread_line, track_kind,
};
use crate::domain::{is_ask, parse_question};
use crate::harness::{WakePath, WakeRow, wake_row};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

const TICK_KEY: &str = "delivery:tick";
const SINCE_KEY: &str = "delivery:since";
/// The first run that looked at replies with no `@` (#3039).
const REPLY_SINCE_KEY: &str = "delivery:reply-since";
/// The least time between two runs of the driver from the hooks and the watcher.
const TICK_SECS: i64 = 10;
/// How many recent messages one run looks at.
const CANDIDATE_LIMIT: usize = 200;

/// How the driver wakes a recipient that has a watcher: the one thing it does outside the store. A test passes a fake
/// that records the calls.
pub trait WakePort {
    /// Make the watcher of `recipient` point at message `seq` of `room` again.
    fn rewake(&self, room: &str, recipient: &str, seq: i64) -> Result<()>;
}

/// The real port: the watcher keeps its own cursor (`wake_seq`), so moving it back to before the message makes the
/// watcher it already runs point at the message again.
struct StorePort<'a, S: Store>(&'a S);

impl<S: Store> WakePort for StorePort<'_, S> {
    fn rewake(&self, room: &str, recipient: &str, seq: i64) -> Result<()> {
        self.0.rewind_wake(room, recipient, seq)
    }
}

/// The wake path of a member's harness, from the row of `harness::wake_row` (#2324).
fn path_of(harness: Option<&str>) -> Path {
    path_of_row(&wake_row(harness.unwrap_or("")))
}

/// The path the driver retries a row's idle session by. The default counts only when the row says it reaches an idle
/// session; the fallback is a waking path or nothing. The channel and the watcher share the member's wake cursor, so
/// one rewind makes either announce the message again (the channel re-emits its one line notification). The hook and
/// the CLI pull paths wake nothing, so a row that has only those has no path.
pub(super) fn path_of_row(row: &WakeRow) -> Path {
    let by = |p: WakePath| match p {
        // the inbox watcher keeps the same wake cursor as the retired asyncRewake one (#3168)
        WakePath::WakeWatcher | WakePath::InboxWake => Some(Path::Watcher),
        WakePath::Channel => Some(Path::Channel),
        _ => None,
    };
    row.wakes_idle
        .then(|| by(row.default))
        .flatten()
        .or_else(|| row.fallback.and_then(by))
        .unwrap_or(Path::None)
}

impl<S: Store> Gateway<S> {
    /// Run the driver when it has not run in the last few seconds. Errors are the caller's to ignore: tracking must
    /// never fail a hook or a watcher.
    pub fn retry_due(&self) -> Result<usize> {
        let now = self.now();
        let last = self
            .store
            .policy_get(TICK_KEY)?
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        if now - last < TICK_SECS {
            return Ok(0);
        }
        self.store
            .policy_set(TICK_KEY, Some(&now.to_string()), now)?;
        self.retry_due_with(&StorePort(&self.store))
    }

    /// One run of the driver with the given wake port. Returns how many steps it took (rows written).
    pub fn retry_due_with(&self, port: &dyn WakePort) -> Result<usize> {
        let now = self.now();
        // messages posted before the first run are not tracked, so an upgrade fires nothing for old mail
        let since = self.first_run(SINCE_KEY, now)?;
        let reply_since = self.first_run(REPLY_SINCE_KEY, now)?;
        let from = since.max(now - TRACK_EXPIRY_SECS + 1);
        let candidates =
            self.store
                .tracking_candidates(from, now - RETRY_RUNG_SECS[0], CANDIDATE_LIMIT)?;
        // oldest first, so the oldest messages of a pair take its open slots (the store lists newest first)
        let mut candidates = candidates;
        candidates.sort_by(|(ra, a), (rb, b)| (a.ts, ra, a.seq).cmp(&(b.ts, rb, b.seq)));
        // a run looks at up to 200 messages of a few rooms: what belongs to a room is read once for all of them (#2973)
        let _held = self.hold_room_policy();
        let mut rooms: HashMap<String, (Vec<MemberInfo>, Vec<Message>)> = HashMap::new();
        let mut woken: HashSet<String> = HashSet::new();
        let mut steps = 0;
        for (room, m) in candidates {
            // an older reply with no `@` was not tracked when it was posted, so it fires nothing now (#3039)
            let old_reply = m.ts < reply_since
                && reply_target(&m.body).is_some()
                && !m.body.contains('@')
                && self.dm_pair(&room)?.is_none();
            if !old_reply && !Self::without_canary(vec![m.clone()]).is_empty() {
                let held = match rooms.entry(room.clone()) {
                    Entry::Occupied(e) => e.into_mut(),
                    Entry::Vacant(e) => e.insert((
                        self.store.members(&room)?,
                        self.store.words(&room, &SETTLING_PREFIXES)?,
                    )),
                };
                steps += self.retry_message((&room, &held.0, &held.1), &m, port, &mut woken)?;
            }
        }
        // finished trackings are kept a week past their last row (well past the expiry), then dropped
        self.store.prune_attempts(now - PRUNE_AFTER_SECS)?;
        Ok(steps)
    }

    /// The time kept under `key`, which is `now` on the run that first asks.
    fn first_run(&self, key: &str, now: i64) -> Result<i64> {
        if let Some(t) = self
            .store
            .policy_get(key)?
            .and_then(|v| v.parse::<i64>().ok())
        {
            return Ok(t);
        }
        self.store.policy_set(key, Some(&now.to_string()), now)?;
        Ok(now)
    }

    fn retry_message(
        &self,
        (room, members, words): (&str, &[MemberInfo], &[Message]),
        m: &Message,
        port: &dyn WakePort,
        woken: &mut HashSet<String>,
    ) -> Result<usize> {
        let now = self.now();
        let dm_room = self.dm_pair(room)?.is_some();
        // only an ask or a question has an asker: a reply word about any other line is about nobody's ask (#3039)
        let author = match reply_target(&m.body) {
            Some(n) => self
                .store
                .tail(room, n - 1, 1)?
                .into_iter()
                .find(|a| a.seq == n && (is_ask(&a.body) || parse_question(&a.body).is_some()))
                .map(|a| a.sender),
            None => None,
        };
        // the recipients first: what is read about a member is read only for one the message is for
        let mut recipients = Vec::new();
        for member in members {
            if member.joined > 0 && member.joined > m.ts {
                continue;
            }
            let Some(kind) = track_kind(&Facts {
                message: m,
                recipient: &member.name,
                dm_room,
                ask_author: author.as_deref(),
            }) else {
                continue;
            };
            // a subagent has no session of its own to wake: its parent reads for it
            if self
                .store
                .parent_of(&member.name)?
                .is_some_and(|p| !p.is_empty())
            {
                continue;
            }
            recipients.push((member.clone(), kind));
        }
        if recipients.is_empty() {
            return Ok(0);
        }
        let (mut recipients, kinds): (Vec<MemberInfo>, Vec<TrackKind>) =
            recipients.into_iter().unzip();
        self.with_harness_shown(&mut recipients)?;
        self.with_declared_harness(&mut recipients)?;
        let cursors = self.store.member_cursors(room)?;
        let waits = self.store.wait_cursors(room)?;
        let mut steps = 0;
        for (member, kind) in recipients.iter().zip(kinds) {
            let cursor = cursors.iter().find(|c| c.name == member.name);
            let muted = cursor.is_some_and(|c| c.muted);
            let mentioned = crate::domain::mentions(&m.body, &member.name);
            // a muted room is for mentions only
            if muted && !mentioned {
                continue;
            }
            let rows = self.store.attempts_of(room, m.seq, &member.name)?;
            let state = fold(
                m.seq,
                mentioned,
                &Cursors {
                    read: cursor.map_or(0, |c| c.read),
                    hook: cursor.map_or(0, |c| c.hook),
                    wait: waits
                        .iter()
                        .find(|(n, _)| *n == member.name)
                        .map_or(0, |(_, w)| *w),
                    muted,
                },
            );
            let input = Input {
                posted: m.ts,
                state,
                answered: settled(m, &member.name, words),
                path: path_of(
                    member
                        .harness_shown
                        .as_deref()
                        .or(member.declared_harness.as_deref()),
                ),
                rungs_done: rows.iter().filter(|r| r.attempt < CLOSING_ATTEMPT).count() as i64,
                closed: rows.iter().any(|r| r.attempt == CLOSING_ATTEMPT),
                parked_until: member
                    .parked
                    .as_ref()
                    .filter(|p| p.holds(now))
                    .map(|p| p.back_by),
                gone: member.status.as_deref() == Some("done"),
            };
            let row = |attempt: i64, path: Path, outcome: String, told: bool| AttemptRow {
                room: room.to_string(),
                seq: m.seq,
                recipient: member.name.clone(),
                attempt,
                ts: now,
                path: path.word().to_string(),
                outcome,
                told,
            };
            let step = next_step(&input, now);
            // the pair already has its most open trackings: this message is delivered the ordinary way and closed here,
            // so the decision is the same on every later run
            if rows.is_empty()
                && matches!(
                    step,
                    Step::Rung { .. } | Step::Skip { .. } | Step::Resolve { .. }
                )
                && pair_full(self.store.open_tracked_from(&m.sender, &member.name)?)
            {
                let r = row(
                    CLOSING_ATTEMPT,
                    Path::None,
                    format!("closed:{}", Closed::Capped.word()),
                    true,
                );
                steps += usize::from(self.store.record_attempt(&r)?);
                continue;
            }
            match step {
                Step::Wait { .. } | Step::Close(crate::domain::delivery::Closed::Already) => {}
                Step::Close(why) => {
                    let r = row(
                        CLOSING_ATTEMPT,
                        Path::None,
                        format!("closed:{}", why.word()),
                        true,
                    );
                    steps += usize::from(self.store.record_attempt(&r)?);
                }
                Step::Skip { n, reason } => {
                    let r = row(n, input.path, format!("skipped:{reason}"), true);
                    steps += usize::from(self.store.record_attempt(&r)?);
                }
                Step::Resolve { outcome, cause } => {
                    let o = resolved_outcome(outcome, cause, kind);
                    steps += usize::from(self.store.record_attempt(&row(
                        CLOSING_ATTEMPT,
                        input.path,
                        o,
                        false,
                    ))?);
                }
                Step::Rung { n, path, .. } => {
                    let wakes = matches!(path, Path::Watcher | Path::Channel);
                    if wakes && !woken.contains(&member.name) {
                        // at most one wake of a recipient in the spacing, across every sender; messages that fall due in
                        // the same run share the wake
                        let recent = self.store.last_wake_attempt(&member.name, (room, m.seq))?;
                        if recent.is_some_and(|t| now - t < WAKE_SPACING_SECS) {
                            continue;
                        }
                    }
                    // the row is written first: a second run finds it and does nothing
                    if self.store.record_attempt(&row(
                        n,
                        path,
                        "tried".into(),
                        !matches!(path, Path::Hook),
                    ))? {
                        steps += 1;
                        if wakes {
                            woken.insert(member.name.clone());
                            // a failed wake leaves the row (the rung was tried); the next rung is the retry
                            let _ = port.rewake(room, &member.name, m.seq);
                        }
                    }
                }
            }
        }
        Ok(steps)
    }

    /// The lines the caller gets at its hook in a room, once each: the end-of-ladder line for a message it sent, and the
    /// still unread line for a message sent to it that its hook path cannot wake it for. Both are fixed templates over
    /// a validated name and a number.
    pub(super) fn delivery_lines(&self, room: &str, member: &str) -> Result<Vec<String>> {
        let now = self.now();
        let pending = self.store.untold_attempts(room, member)?;
        if pending.is_empty() {
            return Ok(Vec::new());
        }
        let read = self
            .store
            .member_cursors(room)?
            .into_iter()
            .find(|c| c.name == member)
            .map_or(0, |c| c.read);
        let mut lines = Vec::new();
        for (row, sender, posted) in pending {
            if let Some((cause, kind)) = parse_resolved(&row.outcome)
                && sender == member
            {
                lines.push(resolution_line(kind, row.seq, &row.recipient, cause));
            } else if row.recipient == member && row.seq > read {
                lines.push(still_unread_line(&sender, row.seq, now - posted));
            }
            self.store.mark_attempt_told(&row)?;
        }
        Ok(lines)
    }
}

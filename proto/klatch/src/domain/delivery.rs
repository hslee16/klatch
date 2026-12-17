//! Internal delivery tracking and the retry ladder (#2769, design/items/2769-internal-receipts-retries.md and the owner's
//! answers on the ticket). Klatch keeps the state of a message for each recipient (posted, attempted, delivered, shown,
//! read) and uses it to retry and to resolve, never to show the sender a receipt. Everything here is a pure function of
//! structured facts (room kind, cursors, the harness row, a clock the caller passes): no wake path is started, no store
//! is read, no message text is interpreted beyond the `@name` and `question:` words klatch already reads.
//!
//! A transport write never counts as delivered or shown (#555): `delivered` comes only from the recipient's own `wait`
//! returning the message (`wait_seq`), `shown` only from the hook mark and `read` only from the read cursor. A watcher
//! pointer (`wake_seq`) alone proves nothing, so it never ends a retry.

use crate::domain::{
    Attribution, Message, answer_target, closed_target, helper_word_target, mentions,
    parse_question,
};

/// Seconds after the post at which rung 1, 2 and 3 fall due (the owner chose 2, 6 and 15 minutes, fixed for every
/// recipient and every kind of message). Measured against the message time, so they survive a restart.
pub const RETRY_RUNG_SECS: [i64; 3] = [120, 360, 900];

/// A message older than this is never retried; its tracking closes as expired.
pub const TRACK_EXPIRY_SECS: i64 = 86_400;

/// At most one wake of a recipient by the ladder in this many seconds, across every sender and message.
pub const WAKE_SPACING_SECS: i64 = 300;

/// At most this many tracked messages stay open at once for one sender and recipient pair; the next one is still
/// delivered by the ordinary path and is not tracked.
pub const PAIR_OPEN_CAP: usize = 10;

/// A tracking whose newest row is older than this is pruned: well past the 24 hour expiry, so the message can never be
/// picked up again.
pub const PRUNE_AFTER_SECS: i64 = 7 * 86_400;

const _: () = assert!(PRUNE_AFTER_SECS > TRACK_EXPIRY_SECS);

/// Whether a pair that already has `open` tracked messages open takes no more.
pub fn pair_full(open: usize) -> bool {
    open >= PAIR_OPEN_CAP
}

/// The attempt number of the closing row (the rungs are 1 to 3).
pub const CLOSING_ATTEMPT: i64 = 4;

/// Why a message is tracked for a recipient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    /// Any message of a direct message room, to the other member.
    Dm,
    /// A `question:` addressed to the recipient.
    Question,
    /// An answer, `need-info` or close that points at the recipient's own ask.
    Reply,
    /// A message that mentions the recipient with `@name` (the owner decided mentions are tracked, 2026-12-13).
    Mention,
}

impl TrackKind {
    /// The noun the sender's line uses, a fixed word.
    pub fn noun(self) -> &'static str {
        match self {
            TrackKind::Dm => "dm",
            TrackKind::Question => "question",
            TrackKind::Reply | TrackKind::Mention => "message",
        }
    }
}

/// What the store and the room say about one message and one possible recipient. `ask_author` is the sender of the ask
/// the message points at (an answer or a close), when the caller found it in the same room.
pub struct Facts<'a> {
    pub message: &'a Message,
    pub recipient: &'a str,
    pub dm_room: bool,
    pub ask_author: Option<&'a str>,
}

/// The ask number a message is a reply about (an answer, a helper's word, or the asker's close), if it is one.
pub fn reply_target(body: &str) -> Option<i64> {
    helper_word_target(body)
        .or_else(|| answer_target(body))
        .or_else(|| closed_target(body))
}

/// The first characters of the words that can settle a tracked message, for the store to find them by.
pub const SETTLING_PREFIXES: [&str; 6] = [
    "answer to #",
    "declined #",
    "failed #",
    "partial #",
    "need-info #",
    "closed #",
];

/// Whether a later message of the same room shows that the tracked `message` needs no more retries: the recipient
/// answered it (an answer, decline, failure, partial result or `need-info` on its number), its sender closed it, or it
/// was a reply about the recipient's own ask and the recipient has since closed that ask. A typed name never closes for
/// a verified sender.
pub fn settled(message: &Message, recipient: &str, later: &[Message]) -> bool {
    let ask = reply_target(&message.body);
    later.iter().filter(|w| w.seq > message.seq).any(|w| {
        let closes = closed_target(&w.body);
        (w.sender == recipient
            && (helper_word_target(&w.body) == Some(message.seq)
                || (closes.is_some() && closes == ask)))
            || (closes == Some(message.seq)
                && w.sender == message.sender
                && (message.attribution != Attribution::Verified
                    || w.attribution == Attribution::Verified))
    })
}

/// Whether the message is tracked for the recipient and why. The sender is never a recipient. Only structured facts
/// and the `@name` and `question:` words klatch already folds decide it; no other word of the text does.
pub fn track_kind(f: &Facts) -> Option<TrackKind> {
    if f.message.sender == f.recipient {
        return None;
    }
    if f.dm_room {
        return Some(TrackKind::Dm);
    }
    if let Some(q) = parse_question(&f.message.body)
        && q.to.as_deref() == Some(f.recipient)
    {
        return Some(TrackKind::Question);
    }
    if f.ask_author == Some(f.recipient) && reply_target(&f.message.body).is_some() {
        return Some(TrackKind::Reply);
    }
    mentions(&f.message.body, f.recipient).then_some(TrackKind::Mention)
}

/// How a message can reach a recipient that is idle, chosen from the harness row of the recipient (the caller maps the
/// row; this module only needs the result).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Path {
    /// The next hook (a prompt or a tool call) prints it; nothing wakes an idle session.
    Hook,
    /// The wake watcher starts a turn with a pointer.
    Watcher,
    /// The channel notification.
    Channel,
    /// A blocking `klatch wait` is open: it returns the message by itself.
    Wait,
    /// Nothing reaches an idle session.
    None,
}

impl Path {
    /// The word stored in the attempts table.
    pub fn word(self) -> &'static str {
        match self {
            Path::Hook => "hook",
            Path::Watcher => "watcher",
            Path::Channel => "channel",
            Path::Wait => "wait",
            Path::None => "none",
        }
    }

    pub fn parse(word: &str) -> Option<Path> {
        [
            Path::Hook,
            Path::Watcher,
            Path::Channel,
            Path::Wait,
            Path::None,
        ]
        .into_iter()
        .find(|p| p.word() == word)
    }
}

/// What the recipient's own side has done with a message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    /// The recipient's `wait` returned it (`wait_seq` reached it).
    pub delivered: bool,
    /// The hook printed it into the model's context (and, in a muted room, it mentions the member).
    pub shown: bool,
    /// The read cursor passed it.
    pub read: bool,
}

/// The cursors that decide a [`State`]: what the store keeps for a member of a room.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursors {
    pub read: i64,
    pub hook: i64,
    pub wait: i64,
    pub muted: bool,
}

/// The state of message `seq` for a recipient with these cursors. `mentioned` says whether the message mentions the
/// recipient (a muted room shows only mentions, so the hook mark passing it does not mean it was shown). A watcher
/// pointer is not an input: it never counts (#555).
pub fn fold(seq: i64, mentioned: bool, c: &Cursors) -> State {
    State {
        delivered: c.wait >= seq,
        shown: c.hook >= seq && (!c.muted || mentioned),
        read: c.read >= seq,
    }
}

/// Everything `next_step` needs about one message and one recipient.
#[derive(Debug, Clone, Copy)]
pub struct Input {
    /// The message time.
    pub posted: i64,
    pub state: State,
    /// The message was answered or closed since ([`settled`]).
    pub answered: bool,
    pub path: Path,
    /// How many rung rows (1 to 3) are already written.
    pub rungs_done: i64,
    /// The closing row exists (the tracking ended).
    pub closed: bool,
    /// The recipient is parked until this time, if so.
    pub parked_until: Option<i64>,
    /// The recipient has `status: done` or is gone.
    pub gone: bool,
}

/// How a tracking ended without a word to the sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    Already,
    Read,
    Answered,
    Gone,
    Expired,
    /// The pair already had the most open tracked messages.
    Capped,
}

impl Closed {
    pub fn word(self) -> &'static str {
        match self {
            Closed::Already => "already",
            Closed::Read => "read",
            Closed::Answered => "answered",
            Closed::Gone => "gone",
            Closed::Expired => "expired",
            Closed::Capped => "capped",
        }
    }
}

/// How a tracking ended with a line to the sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Nothing ever reached the recipient's session.
    Unreached,
    /// The session took it in and never read it.
    Unread,
}

impl Ending {
    pub fn word(self) -> &'static str {
        match self {
            Ending::Unreached => "unreached",
            Ending::Unread => "unread",
        }
    }
}

/// The cause the ladder knows, fixed words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    NoPath,
    Exhausted,
}

impl Cause {
    pub fn word(self) -> &'static str {
        match self {
            Cause::NoPath => "no-path",
            Cause::Exhausted => "exhausted",
        }
    }
}

/// The next thing to do for one message and one recipient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Tracking is over; write the closing row (unless it already exists) and tell nobody.
    Close(Closed),
    /// Nothing is due; look again at this time (or whenever a cursor moves).
    Wait { until: i64 },
    /// Do rung `n` by `path`. `reworded` is set when the recipient already has the message and has not read it, so the
    /// line says it is unread instead of saying there is news.
    Rung { n: i64, path: Path, reworded: bool },
    /// Rung `n` is due and nothing can be done by this path: write it as skipped for this fixed reason.
    Skip { n: i64, reason: &'static str },
    /// The ladder is over and the message is still not read: tell the sender once.
    Resolve { outcome: Ending, cause: Cause },
}

fn outcome_of(state: &State) -> Ending {
    if state.delivered || state.shown {
        Ending::Unread
    } else {
        Ending::Unreached
    }
}

/// The next step at `now`. Pure: a table of (state, path, age) to step.
pub fn next_step(i: &Input, now: i64) -> Step {
    if i.closed {
        return Step::Close(Closed::Already);
    }
    if i.state.read {
        return Step::Close(Closed::Read);
    }
    if i.answered {
        return Step::Close(Closed::Answered);
    }
    if i.gone {
        return Step::Close(Closed::Gone);
    }
    let age = now - i.posted;
    if age >= TRACK_EXPIRY_SECS {
        return Step::Close(Closed::Expired);
    }
    // a parked member is not retried until it is back, and the wait does not count against the three
    if let Some(back) = i.parked_until.filter(|b| *b > now) {
        return Step::Wait { until: back };
    }
    if i.path == Path::None {
        return if age < RETRY_RUNG_SECS[0] {
            Step::Wait {
                until: i.posted + RETRY_RUNG_SECS[0],
            }
        } else {
            Step::Resolve {
                outcome: outcome_of(&i.state),
                cause: Cause::NoPath,
            }
        };
    }
    let done = i.rungs_done.clamp(0, RETRY_RUNG_SECS.len() as i64);
    if done as usize >= RETRY_RUNG_SECS.len() {
        return Step::Resolve {
            outcome: outcome_of(&i.state),
            cause: Cause::Exhausted,
        };
    }
    let due = i.posted + RETRY_RUNG_SECS[done as usize];
    if now < due {
        return Step::Wait { until: due };
    }
    let n = done + 1;
    // a check that came late does not fire the missed rungs one after another: it skips them
    let due_now = RETRY_RUNG_SECS.iter().filter(|s| age >= **s).count() as i64;
    if n < due_now {
        return Step::Skip { n, reason: "late" };
    }
    match i.path {
        Path::Hook if n == 1 => Step::Skip {
            n,
            reason: "no-wake",
        },
        Path::Wait => Step::Skip {
            n,
            reason: "waiting",
        },
        path => Step::Rung {
            n,
            path,
            reworded: i.state.delivered || i.state.shown,
        },
    }
}

/// The one line the sender gets when the ladder ends with the message not read. A fixed template over a validated name
/// and a number: it names the outcome and the cause in one sentence and never says what the recipient saw.
pub fn resolution_line(kind: TrackKind, seq: i64, recipient: &str, cause: Cause) -> String {
    let why = match cause {
        Cause::NoPath => format!("{recipient} has no way to be woken while idle"),
        Cause::Exhausted => format!("{recipient} did not act on it"),
    };
    format!(
        "your {} #{seq} to {recipient} was not acted on after 3 tries over 15 minutes ({why}). Try another member, or use klatch ask so the board carries it.",
        kind.noun()
    )
}

/// The line a recipient gets at its next hook for a rung that cannot wake it: sender, number and age, no text.
pub fn still_unread_line(sender: &str, seq: i64, age_secs: i64) -> String {
    format!(
        "still unread: message #{seq} from {sender}, posted {} ago",
        crate::domain::parked::span(age_secs)
    )
}

/// One row of the attempts table: a rung (attempts 1 to 3) or the closing row (attempt 4). Names, numbers, times and
/// fixed words only, never message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptRow {
    pub room: String,
    pub seq: i64,
    pub recipient: String,
    pub attempt: i64,
    pub ts: i64,
    pub path: String,
    /// `tried`, `skipped:REASON`, `closed:WORD` or `resolved:ENDING:CAUSE:NOUN`.
    pub outcome: String,
    /// The line this row asks for (the sender's resolution, the recipient's still unread) was printed.
    pub told: bool,
}

/// The outcome word of a closing row that tells the sender: `resolved:ENDING:CAUSE:NOUN`.
pub fn resolved_outcome(ending: Ending, cause: Cause, kind: TrackKind) -> String {
    format!(
        "resolved:{}:{}:{}",
        ending.word(),
        cause.word(),
        kind.noun()
    )
}

/// The cause and the noun of a `resolved:` outcome word, as `resolution_line` needs them.
pub fn parse_resolved(outcome: &str) -> Option<(Cause, TrackKind)> {
    let mut it = outcome.strip_prefix("resolved:")?.split(':');
    let _ending = it.next()?;
    let cause = match it.next()? {
        "no-path" => Cause::NoPath,
        "exhausted" => Cause::Exhausted,
        _ => return None,
    };
    let kind = match it.next()? {
        "dm" => TrackKind::Dm,
        "question" => TrackKind::Question,
        "message" => TrackKind::Mention,
        _ => return None,
    };
    Some((cause, kind))
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;

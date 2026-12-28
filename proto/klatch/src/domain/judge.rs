//! The `Judge` seam (DESIGN D4, R31). A judge screens one queued message for channel safety and nothing else: label
//! leaks, scrubber and deny-list matches, injection-shaped text. It never rates the quality or correctness of any
//! agent's work (the non-goal in section 3). Klatch works with no judge: `NullJudge` decides nothing, so an item
//! stays queued, and label enforcement, which is inline and fails closed, never waits on a judge.

use super::LabelChain;
use super::budget::{MAX_DENY_REASON_BYTES, MAX_POST_BYTES};

/// A queued message as a judge sees it: the message text loaded when the item is judged (the queue keeps no copy)
/// and why it was queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub id: i64,
    pub room: String,
    pub seq: i64,
    /// The label the message would cross to.
    pub to_label: String,
    /// The label the message was posted under. Empty when unknown, which a label-gated judge treats as above its
    /// gate.
    pub from_label: String,
    pub reason: String,
    pub text: String,
    /// The room a verdict would release the message into, for a crossing request (#1751); empty for a plain item.
    /// Only the reviewer is shown it. No judge prompt uses it, and the requester's name is never on an item: one
    /// message can wait once per requester and target room, and the reviewer needs the place, not the person.
    pub to_room: String,
}

/// What a judge returns. `Defer` means "no decision": the item stays queued, which is how an unreachable or absent
/// judge shows up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Allow with this text in place of the original.
    Redact(String),
    Deny(String),
    Defer,
}

impl Verdict {
    /// The word recorded in the queue and the audit.
    pub fn word(&self) -> &'static str {
        match self {
            Verdict::Allow => "allow",
            Verdict::Redact(_) => "redact",
            Verdict::Deny(_) => "deny",
            Verdict::Defer => "defer",
        }
    }

    /// Whether this is a redaction with nothing to post: empty or only whitespace, which a post refuses (#145). It is
    /// not a verdict (#2512).
    pub fn is_blank_redaction(&self) -> bool {
        matches!(self, Verdict::Redact(text) if text.trim().is_empty())
    }

    /// Whether this is a redaction larger than a post may hold. Like a blank one, it is not a verdict (#2522).
    pub fn is_oversize_redaction(&self) -> bool {
        matches!(self, Verdict::Redact(text) if text.len() > MAX_POST_BYTES)
    }

    /// Whether this is a deny whose reason is over `MAX_DENY_REASON_BYTES`. The reason is held whole in the queue row
    /// and the audit, so it is bounded, and refused rather than cut (#2578, #2674).
    pub fn is_oversize_deny(&self) -> bool {
        matches!(self, Verdict::Deny(why) if why.len() > MAX_DENY_REASON_BYTES)
    }
}

/// One function: take a queued item, return a verdict. Channel safety only.
pub trait Judge {
    fn judge(&self, item: &ReviewItem) -> Verdict;

    /// The verdict and, when the judge deferred on purpose rather than failing (the hosted judge below its
    /// confidence band, #1013), a note saying why. The note carries no message text and no model text. The queue
    /// drain audits it; the breaker does not count such a deferral as a failure.
    fn judge_noted(&self, item: &ReviewItem) -> (Verdict, Option<String>) {
        (self.judge(item), None)
    }
}

/// The default judge: decides nothing.
pub struct NullJudge;

impl Judge for NullJudge {
    fn judge(&self, _item: &ReviewItem) -> Verdict {
        Verdict::Defer
    }
}

/// The one label gate every hosted reader shares: true only when the ceiling is set, and both it and `label` are in the
/// chain, and `label` is strictly below the ceiling. Anything else is false (fail closed).
pub fn label_below_ceiling(chain: &LabelChain, ceiling: Option<&str>, label: &str) -> bool {
    let Some(max) = ceiling else { return false };
    match (chain.rank(label), chain.rank(max)) {
        (Some(held), Some(ceiling)) => held < ceiling,
        _ => false,
    }
}

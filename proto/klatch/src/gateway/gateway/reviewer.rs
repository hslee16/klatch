//! The quarantined reviewer (#51, DESIGN D4): a member that reads one flagged message at a time and records a
//! verdict through the review queue, and can do nothing else. It has no tools and no write path to any room: every
//! operation but the two review ones is refused before the guard is asked, so no guard can be configured to let it
//! post, claim or change policy. It holds one role in the same `role:<member>` policy entry the librarian uses, so
//! a member is never two roles at once (`roles.rs`).

use super::roles::RoleChange;
use super::*;
use crate::domain::{ReviewItem, Verdict};
use crate::gateway::judge::{PendingPages, load_item, oversize_deny_reason, record};
use crate::store::QueuedReview;

/// The frozen pre-refactor reviewer view, the differential oracle of `tests/reviewer_diff.rs` (#1441).
#[cfg(test)]
#[path = "reviewer_legacy.rs"]
mod legacy;

const REVIEWER: &str = "reviewer";

/// The most characters of a held quote a reviewer is shown, after escaping.
const QUOTE_MAX: usize = 240;

/// The quote of the words the injection rule held, for the reviewer beside the rule name (#1732), when the item's flag
/// names that rule. It is the sender's text, so it is shown as DATA: one line, control characters flattened, bidi and
/// invisible characters and backslashes written as `\u{..}` escapes, double quotes made single so the quote cannot
/// close early or start a field of its own, capped, and last in the reason so nothing follows it. No credential is
/// ever quoted (`injection_excerpt` gives none for text that has one). Other rules are not quoted.
fn held_quote(flag: &str, text: &str) -> Option<String> {
    if !flag.contains("screen:injection") {
        return None;
    }
    let excerpt = crate::domain::injection_excerpt(text)?;
    let shown = crate::domain::safe_clip(&excerpt.replace('"', "'"), QUOTE_MAX);
    Some(format!("quoted data: \"{shown}\""))
}

/// The item's reason with why a judge flagged it (the rules, or the hosted judge) appended: plain data, not an
/// instruction to the reviewer, and the held quote last when the flag names the injection rule. An empty flag adds nothing.
fn flagged_reason(reason: &str, flag: &str, text: &str) -> String {
    if flag.is_empty() {
        return reason.to_string();
    }
    let flagged = format!("{reason}; judge flag (data): {flag}");
    match held_quote(flag, text) {
        Some(quote) => format!("{flagged}; {quote}"),
        None => flagged,
    }
}

impl<S: Store> Gateway<S> {
    /// Give a member the reviewer role, or take it away.
    pub fn admin_set_reviewer(&self, who: &Principal, member: &str, on: bool) -> Result<()> {
        self.set_role(
            who,
            RoleChange {
                member,
                role: Role::Reviewer,
                on,
            },
        )
    }

    /// The review operations' own entry: the member check, the role and guard, and a record of a refusal.
    fn admit_review(&self, who: &Principal, op: &Operation) -> Result<()> {
        check_member(who)?;
        self.check_guard(who, op).inspect_err(|e| {
            self.note_refusal(who, ("", op.name()), e);
        })
    }

    /// The oldest waiting item the reviewer is cleared to read, with its text, or `None`. An item in a room above
    /// the reviewer's clearance is skipped, not shown: the human grants clearance to the reviewer like any member.
    pub fn review_next(&self, who: &Principal) -> Result<Option<ReviewItem>> {
        self.admit_review(who, &Operation::ReviewNext)?;
        let mut pages = PendingPages::new();
        while let Some(page) = pages.next(&self.store)? {
            for q in page {
                if !self.readable_by(who, &q) {
                    continue;
                }
                if let Some(item) = load_item(&self.store, &q)? {
                    return self.shown_item(&q, item).map(Some);
                }
            }
        }
        Ok(None)
    }

    /// Whether the reviewer may read the item at all: its room and its target room (if any) are within clearance.
    fn readable_by(&self, who: &Principal, q: &QueuedReview) -> bool {
        self.check_clearance(who, &q.room).is_ok() && self.may_see_target(who, q)
    }

    /// The item as the reviewer reads it: the target's current label and the judge's flag appended to the reason.
    fn shown_item(&self, q: &QueuedReview, mut item: ReviewItem) -> Result<ReviewItem> {
        if !q.to_room.is_empty() {
            // the label a release would use is the target's current one, not the one at queue time
            // (#1767); the reviewer already passed clearance on this room, so showing it leaks nothing
            item.to_label = self.room_label(&q.to_room)?;
        }
        item.reason = flagged_reason(&item.reason, &q.detail, &item.text);
        Ok(item)
    }

    /// Whether the reviewer may be told where an item would be released: a plain item has no target room, and a
    /// crossing's target must pass the same clearance check as the source. An item whose target the reviewer cannot
    /// read is treated like one whose text it cannot read (skipped, its room name never shown), so the target room
    /// is no side channel to a room above the reviewer's clearance (#1751). A verdict on such an item answers as a missing
    /// id, never with a clearance refusal, whose text names the room and its label (#1760).
    fn may_see_target(&self, who: &Principal, q: &QueuedReview) -> bool {
        q.to_room.is_empty() || self.check_clearance(who, &q.to_room).is_ok()
    }

    /// Record the reviewer's verdict (allow, redact or deny) on a waiting item. It is final: only a waiting item
    /// takes a verdict, so a deny cannot be overridden, and a deferral is not a verdict, nor is a redaction that is
    /// empty or only whitespace (#2512) or larger than a post may hold (#2522): the item stays waiting. One that loses to
    /// a verdict
    /// recorded meanwhile answers as a missing id and is not audited (#2345).
    pub fn review_verdict(&self, who: &Principal, id: i64, verdict: &Verdict) -> Result<()> {
        self.admit_review(who, &Operation::ReviewVerdict { id })?;
        if *verdict == Verdict::Defer {
            return Err(Error::Invalid("a verdict is allow, redact or deny".into()));
        }
        if verdict.is_blank_redaction() {
            return Err(Error::Invalid(
                "a redaction cannot be empty: give the text to release in its place, or deny"
                    .into(),
            ));
        }
        if let Verdict::Redact(text) = verdict {
            self.check_post_size(text)?;
        }
        if verdict.is_oversize_deny() {
            return Err(oversize_deny_reason());
        }
        let waiting = self.store.pending_reviews(usize::MAX >> 1)?;
        // an item in a room the reviewer cannot read, source or target, answers exactly as a missing id does: a
        // clearance refusal would carry the room's name and label, and review ids are sequential (#1760)
        let q = waiting
            .into_iter()
            .find(|q| q.id == id)
            .filter(|q| self.check_clearance(who, &q.room).is_ok() && self.may_see_target(who, q));
        let missing = || Error::Invalid(format!("no waiting review {id}"));
        let Some(q) = q else {
            return Err(missing());
        };
        let why = match verdict {
            Verdict::Deny(why) => why.as_str(),
            _ => "",
        };
        let note = format!("by {}: {}", who.member, why);
        if !record(&self.store, &q, (verdict, &note), (REVIEWER, self.now()))? {
            return Err(missing());
        }
        self.release_pending(&who.member).map(|_| ())
    }
}

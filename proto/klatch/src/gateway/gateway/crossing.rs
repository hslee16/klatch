//! Crossings (#497, DESIGN D4): the pipeline that makes the review queue real. A crossing is one thing only: a member
//! asks that a message in a higher-labelled room be copied into a lower-labelled one. Nothing else enqueues, so
//! nothing crosses by accident. The request is checked against the floors, queued as a pointer, and held until a
//! verdict (the judge or the reviewer) comes back; `allow` and `redact` then post the text into the target room and
//! `deny` posts nothing. The floors are checked again at release, so a term added between the request and the verdict
//! still stops it, and so are the requester's right to post in the target (#2340) and to read the source (#2446), so
//! a stop made in between holds. A release also waits for the limits a post waits for: the requester's rate limit
//! (#2526) and the burst limit of the target room (#2527). A waiting item stays due and is tried again by the next
//! run; it blocks nothing and the items after it are released in their turn. Every outcome is audited without the text. Each item is looked up, posted, marked and audited in one write
//! transaction, so two processes releasing at once, or one that dies half way, never post it twice or lose it (#2504).

use super::*;
use crate::domain::{Attribution, CrossingStatus, NEXT_STEP};
use crate::gateway::judge::load_item;
use crate::store::{NewAudit, NewMessage, NewReview, QueuedReview};

/// What a call to `release_crossings` did to one item.
pub type Applied = (i64, &'static str);

/// What the checks of one due item decided.
enum Step {
    /// The word to mark it with and the sequence number of the post, if it was posted.
    Done(String, Option<i64>),
    /// It must wait for a limit; nothing is written and it stays due.
    Wait,
}

/// What one look at the queue did.
enum Next {
    Applied(Applied),
    /// The oldest item not yet passed over must wait (its id).
    Waiting(i64),
    Nothing,
}

/// How many crossings one member may have waiting for a verdict at once (#1736). Raisable or lowerable by the human
/// through the policy key `crossing:cap` (`admin_set_crossing_cap`).
pub(super) const DEFAULT_CROSSING_CAP: usize = 20;
/// How many crossings may wait in all, whoever asked (#1745). A fixed bound, not a setting: the per-member cap alone
/// leaves the queue bounded only by the number of identities, and this is the fail-closed ceiling over them (default
/// per-member cap 20 times 50 members). Its refusal is the same rule, `crossing-cap`, with no message text.
pub(super) const TOTAL_CROSSING_CAP: usize = 1000;
/// The most the cap may be set to.
const MAX_CROSSING_CAP: usize = 10_000;
/// A member is told of the cap in the refusal record once a minute.
const CAP_REFUSAL_WINDOW_SECS: i64 = 60;
const CAP_KEY: &str = "crossing:cap";
const RELEASED: &str = "released";
const BLOCKED: &str = "blocked";
/// The message kind of a released crossing (#679); its payload is `room#seq` of the source.
pub const CROSSED_KIND: &str = "crossed";

impl<S: Store> Gateway<S> {
    /// Ask for message `seq` of `from` to be copied into `to`. The caller must be able to read the source and post
    /// to the target, the target must be labelled strictly below the message, and the text must already pass the
    /// floors for the target. Returns the queue id; nothing moves until a verdict.
    pub fn request_crossing(&self, who: &Principal, from: &str, seq: i64, to: &str) -> Result<i64> {
        check_member(who)?;
        check_room(from)?;
        check_room(to)?;
        self.authorize(who, &Operation::read(from, false))?;
        self.authorize(who, &post_op(to))?;
        if !self.store.rooms_of(&who.member)?.iter().any(|r| r == to) {
            return Err(Error::Invalid(format!(
                "you have not joined {to}: join it first (klatch join {to}), then ask again",
                to = shown(to)
            )));
        }
        let probe = QueuedReview::pointer(from, seq);
        let Some(item) = load_item(&self.store, &probe)? else {
            return Err(Error::Invalid(format!(
                "no message {seq} in room {from}",
                from = shown(from)
            )));
        };
        let label = self.message_label(from, seq)?;
        let to_label = self.room_label(to)?;
        let chain = self.chain()?;
        if chain.rank(&to_label) >= chain.rank(&label) {
            return Err(Error::Invalid(format!(
                "room {to} is labelled {to_label}, not below the message ({label}): post it there directly",
                to_label = shown(to_label),
                label = shown(label),
                to = shown(to)
            )));
        }
        let may_pause = || self.may_write(who, &post_op(to));
        self.refuse_text(who, (to, "crossing"), (&item.text, &may_pause))?;
        let new = NewReview::new(from, seq, &to_label, "crossing").crossing(to, &who.member);
        // counted and queued in one store transaction, so concurrent processes of one member cannot both take the
        // last place
        let cap = self.crossing_cap()?;
        match self
            .store
            .enqueue_review_capped(&new, self.now(), cap, TOTAL_CROSSING_CAP)?
        {
            Some(id) => Ok(id),
            None => {
                // only the wording depends on which bound stopped it; both fail closed the same way
                let own = self.store.waiting_crossings_of(&who.member)? >= cap;
                Err(self.crossing_cap_refusal(who, from, cap, own))
            }
        }
    }

    /// The cap on one member's waiting crossings: the human's setting, else the default. A stored value that does not
    /// parse or is out of range is ignored, so the cap stays in force.
    pub(super) fn crossing_cap(&self) -> Result<usize> {
        Ok(self
            .store
            .policy_get(CAP_KEY)?
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| (1..=MAX_CROSSING_CAP).contains(n))
            .unwrap_or(DEFAULT_CROSSING_CAP))
    }

    /// Only the human: set how many crossings one member may have waiting (1 to 10000), or with `None` put the default
    /// back (#1736).
    pub fn admin_set_crossing_cap(&self, who: &Principal, cap: Option<usize>) -> Result<()> {
        if cap.is_some_and(|n| !(1..=MAX_CROSSING_CAP).contains(&n)) {
            return Err(Error::Invalid(format!(
                "the crossing cap is 1 to {MAX_CROSSING_CAP} waiting crossings per member, or off for the default"
            )));
        }
        let target = cap.map_or("off".to_string(), |n| n.to_string());
        self.administer(who, ("crossing-cap", &target), |now| {
            self.store
                .policy_set(CAP_KEY, cap.map(|n| n.to_string()).as_deref(), now)?;
            Ok(String::new())
        })
    }

    /// The refusal for a requester at the cap: it names the number and what frees a place, never a message or its
    /// text. It is kept as a refusal record (not a safety rule, so it does not trip the breaker), at most one row a
    /// minute per member however many requests are refused, so a loop of requests cannot grow the table; every
    /// request is still refused.
    fn crossing_cap_refusal(&self, who: &Principal, from: &str, cap: usize, own: bool) -> Error {
        let reason = if own {
            format!(
                "you already have {cap} crossings waiting for a verdict, the most allowed; {NEXT_STEP}wait for a verdict on one (klatch crossings), then ask again"
            )
        } else {
            format!(
                "the queue already holds {TOTAL_CROSSING_CAP} crossings waiting for a verdict, the most allowed in all; {NEXT_STEP}wait until the reviewer has decided some, then ask again"
            )
        };
        let e = Error::Refused {
            rule: "crossing-cap".into(),
            reason,
        };
        self.note_refusal_unless_recent(who, (from, "crossing"), &e, CAP_REFUSAL_WINDOW_SECS);
        e
    }

    /// The label the message was posted under.
    fn message_label(&self, room: &str, seq: i64) -> Result<String> {
        let found = self.store.tail(room, seq - 1, 1)?;
        let m = found.into_iter().find(|m| m.seq == seq);
        Ok(m.map(|m| m.label)
            .unwrap_or_else(|| self.room_label(room).unwrap_or_default()))
    }

    /// Apply every verdict that has not been applied: post allowed and redacted crossings into their target rooms,
    /// after checking the floors and the requester's right to post there once more. Safe to run again, and from several
    /// processes at once; an item is applied once. Returns what happened to each item this call applied. It is made on behalf of `who` (#836): the launcher's judge, never nobody. It is an admin
    /// act (`release-crossings`) that goes through the role check and the guard, and a refusal is kept; only the
    /// human at a terminal has it (no role holder's list names it). Each audit row says who released it.
    pub fn release_crossings(&self, who: &Principal) -> Result<Vec<Applied>> {
        check_member(who)?;
        self.check_guard(who, &Operation::admin("release-crossings", ""))
            .inspect_err(|e| {
                // the admin-scope refusal is already noted by the role check
                if !matches!(e, Error::Refused { rule, .. } if rule == "admin-scope") {
                    self.note_refusal(who, ("", "release-crossings"), e);
                }
            })?;
        self.release_pending(&who.member)
    }

    /// The release itself, for a caller that has already been guarded: `by` is recorded as the releaser. An item that
    /// must wait (`Step::Wait`) is looked at once in a run and then passed over, so a run ends, a waiting item holds
    /// up none after it, and a run looks past at most `DRAIN_LIMIT` waiting items.
    pub(super) fn release_pending(&self, by: &str) -> Result<Vec<Applied>> {
        let mut out = Vec::new();
        let mut waiting: Vec<i64> = Vec::new();
        while out.len() < crate::gateway::DRAIN_LIMIT && waiting.len() < crate::gateway::DRAIN_LIMIT
        {
            // a look without the write lock, so a run with nothing due waits for no writer
            if self.store.unapplied_reviews(waiting.len() + 1)?.len() <= waiting.len() {
                break;
            }
            match self.release_next(by, &waiting)? {
                Next::Applied(applied) => out.push(applied),
                Next::Waiting(id) => waiting.push(id),
                Next::Nothing => break,
            }
        }
        Ok(out)
    }

    /// Apply the oldest due item that this run has not passed over, if there still is one. The look, the checks, the
    /// post, the mark and the audit row are one write transaction (#2504): another releaser waits for it and then no
    /// longer finds the item, and a process that stops anywhere inside keeps none of it, so the item is still due. An
    /// item that waits writes nothing. The notifier is told after the commit, when others can read the message.
    fn release_next(&self, by: &str, passed: &[i64]) -> Result<Next> {
        let mut done = Next::Nothing;
        let mut posted = None;
        self.store.atomically(&mut || {
            done = Next::Nothing;
            posted = None;
            let due = self.store.unapplied_reviews(passed.len() + 1)?;
            let Some(q) = due.into_iter().find(|q| !passed.contains(&q.id)) else {
                return Ok(());
            };
            let (outcome, seq) = match self.apply_one(&q)? {
                Step::Wait => {
                    done = Next::Waiting(q.id);
                    return Ok(());
                }
                Step::Done(outcome, seq) => (outcome, seq),
            };
            self.store.mark_review_applied(q.id, &outcome)?;
            let word = if outcome == RELEASED {
                RELEASED
            } else {
                BLOCKED
            };
            self.audit_crossing(&q, word, by)?;
            done = Next::Applied((q.id, word));
            posted = seq.map(|seq| (q.to_room, seq, q.requester));
            Ok(())
        })?;
        if let Some((room, seq, sender)) = posted {
            self.notifier.posted(&room, seq, &sender);
        }
        Ok(done)
    }

    /// Post one due item, or say what stops it: the word to mark it with and the sequence number of a post, or that it
    /// must wait for a limit a post waits for (#2526, #2527). The blocking checks come first, so an item that can
    /// never be released is blocked whatever it would otherwise wait for.
    fn apply_one(&self, q: &QueuedReview) -> Result<Step> {
        let stopped_by = |category| Ok(Step::Done(blocked(category), None));
        let Some(text) = self.text_to_release(q)? else {
            return stopped_by("gone");
        };
        // a release writes to the store directly, so the rules a post applies to its body are applied here (#145). No
        // verdict records such a redaction now; one already recorded is blocked, not posted (#2512, #2522)
        if text.trim().is_empty() {
            return stopped_by("empty");
        }
        // before the floors, so they never read more than a post may hold (#1825)
        if self.check_post_size(&text).is_err() {
            return stopped_by("too-large");
        }
        let asker = Principal::unattributed(&q.requester);
        // the floors come first, so a hit is noticed whoever asked; it pauses the target only if the requester could
        // still post there (#2337)
        let may_pause = || self.may_write(&asker, &post_op(&q.to_room));
        if let Err(e) = self.refuse_text(&asker, (&q.to_room, "crossing"), (&text, &may_pause)) {
            return stopped_by(category_of(&e));
        }
        // the requester asked as a reader of the source and a poster in the target; neither may have been lost since
        // (#2340, #2446). A credential that ended since is not a loss: a normal end of a session sets the same flag.
        if !self.may_still_read(&asker, &q.room)? || !self.may_still_post(&asker, &q.to_room)? {
            return stopped_by("stopped");
        }
        // the limits a post waits for: the item stays due and is tried again by a later run (#2526, #2527)
        if self.rate_wait(&q.requester)?.is_some()
            || self.room_burst_wait(&q.requester, &q.to_room)?.is_some()
        {
            return Ok(Step::Wait);
        }
        let label = self.room_label(&q.to_room)?;
        // the handoff names the source by room and sequence number, never by its text (#679), unless the name of the
        // room is itself something the floors refuse in the lower room: then it crosses without the name (#2528)
        let source = format!("{}#{}", q.room, q.seq);
        let message = NewMessage::new(
            (&q.to_room, &q.requester),
            Attribution::Unattributed,
            &label,
            &text,
        );
        let message = if self.name_may_cross(&q.room, &q.to_room)? {
            message.with_handoff(CROSSED_KIND, &source)
        } else {
            message.with_kind(CROSSED_KIND)
        };
        let posted = match self.store.post_as(&message, self.now()) {
            Ok(posted) => posted,
            // text the store refuses as invalid (it starts with the prefix of sealed text, which an unsealed room never
            // keeps as a plain body) can never be posted: this item is blocked and recorded, so it is not tried again
            // and the items after it still release (#2256). Any other error (the store itself failing) still stops the run.
            Err(Error::Invalid(_)) => return stopped_by("sealed-text"),
            Err(e) => return Err(e),
        };
        self.ask_exits_after_post(&q.to_room, (&text, None));
        Ok(Step::Done(RELEASED.into(), Some(posted.seq)))
    }

    /// Whether the requester may post in the target now, as when it asked (#2340): the stops, the run, direct-message,
    /// clearance and role rules and the guard, and membership, because a crossing never makes anyone a member (#679).
    /// No refusal is recorded: the requester made no new attempt. A check that fails to run is an error, so the item
    /// stays unapplied.
    fn may_still_post(&self, asker: &Principal, room: &str) -> Result<bool> {
        match self.authorize_quietly(asker, &post_op(room)) {
            Ok(()) => Ok(self
                .store
                .rooms_of(&asker.member)?
                .iter()
                .any(|r| r == room)),
            Err(Error::Refused { .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Whether the requester may still read the source room, as when it asked (#2446): the stops, the run (a room of
    /// a run that has ended is not readable), direct-message, clearance and guard rules. A loss blocks the item for
    /// good, even when the access comes back. No refusal is recorded. A check that fails to run is an error, so the
    /// item stays unapplied.
    fn may_still_read(&self, asker: &Principal, room: &str) -> Result<bool> {
        match self.authorize_quietly(asker, &Operation::read(room, false)) {
            Ok(()) => Ok(true),
            Err(Error::Refused { .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Whether the name of the source room may be written into the lower room (#2528): it may not when the floors
    /// would refuse it there, that is, it has the shape of a credential, carries a canary or matches a private term.
    /// A look only: nothing is recorded and no room is paused, because the name is not the requester's text.
    fn name_may_cross(&self, source: &str, target: &str) -> Result<bool> {
        if check_no_credentials(source).is_err() {
            return Ok(false);
        }
        for (key, home) in self.store.policy_list(super::tripwire::CANARY)? {
            if home != target && source.contains(key.trim_start_matches(super::tripwire::CANARY)) {
                return Ok(false);
            }
        }
        match self.check_scrub(target, source) {
            Ok(()) => Ok(true),
            Err(Error::Refused { .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The text a verdict lets across: the redaction, or the original for `allow`; none if the original is gone.
    fn text_to_release(&self, q: &QueuedReview) -> Result<Option<String>> {
        if q.verdict == "redact" {
            return Ok(Some(q.redacted.clone()));
        }
        Ok(load_item(&self.store, q)?.map(|i| i.text))
    }

    fn audit_crossing(&self, q: &QueuedReview, outcome: &str, by: &str) -> Result<()> {
        let target = format!("{}#{}", q.room, q.seq);
        let note = format!(
            "{outcome} to {} by {} ({}); applied by {by}",
            q.to_room, q.requester, q.verdict
        );
        self.store
            .record_audit(&NewAudit::new("crossing", &target, &note), self.now())
    }

    /// The caller's own crossings, newest first, each with its state and a fixed reason (#516). It reads only the
    /// caller's rows and takes no guard, like `my_refusals`: a member stopped by the breaker can still learn why.
    /// A deny reason, a redaction, the text and the name of a private term never appear.
    pub fn my_crossings(&self, who: &Principal, limit: usize) -> Result<Vec<CrossingStatus>> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        let rows = self.store.reviews(crate::gateway::DRAIN_LIMIT)?;
        Ok(rows
            .iter()
            .filter(|q| q.requester == who.member)
            .take(limit)
            .map(crossing_status)
            .collect())
    }

    /// What the caller has not yet been told about its crossings that start in `room` (#679): `waiting` once after
    /// the request, then the outcome once. It reads only the caller's rows and posts nothing anywhere.
    pub(crate) fn crossing_notices(&self, room: &str, member: &str) -> Result<Vec<CrossingStatus>> {
        Ok(self
            .store
            .crossing_notices(room, member)?
            .iter()
            .map(crossing_status)
            .collect())
    }

    /// Every queue item, newest first, with its verdict and what became of it. Pointers and outcomes, never text.
    pub fn review_queue(&self, who: &Principal, limit: usize) -> Result<Vec<QueuedReview>> {
        check_member(who)?;
        self.check_guard(who, &Operation::admin("review-queue", ""))?;
        let mut rows = self.store.reviews(limit)?;
        for r in &mut rows {
            r.redacted.clear();
        }
        Ok(rows)
    }
}

/// The applied word a blocked crossing is stored under: `blocked:<category>`, a category and never a rule name.
fn blocked(category: &str) -> String {
    format!("{BLOCKED}:{category}")
}

/// The kind of floor that stopped a crossing, from the refusal's rule. The scrub rule's own name and its term stay
/// with the human: the sender learns only that a private term matched.
fn category_of(e: &Error) -> &'static str {
    match e {
        Error::Refused { rule, .. } if rule.starts_with("scrub:") => "private-term",
        Error::Refused { rule, .. } if rule == "canary" => "canary",
        Error::Refused { rule, .. } if rule.starts_with("credential") => "credential",
        _ => "floor",
    }
}

fn crossing_status(q: &QueuedReview) -> CrossingStatus {
    let (state, why) = status_of(q);
    CrossingStatus {
        id: q.id,
        room: q.room.clone(),
        seq: q.seq,
        to_room: q.to_room.clone(),
        state: state.into(),
        why: why.into(),
    }
}

/// The state and the fixed reason for one queue row, from its verdict and what became of it.
pub(super) fn status_of(q: &QueuedReview) -> (&'static str, &'static str) {
    let category = q.applied.strip_prefix("blocked:");
    match (q.verdict.as_str(), q.applied.as_str(), category) {
        ("", ..) => ("waiting", ""),
        ("deny", ..) => (
            "denied",
            "the reviewer decided this message should not cross to the lower room; ask a human if it is needed there",
        ),
        (_, "released", _) => ("released", ""),
        (_, _, Some("private-term")) => (
            "blocked",
            "the text matches a private-term rule that keeps it out of the lower room (private-term); reword the part that matches and ask again",
        ),
        (_, _, Some("credential")) => (
            "blocked",
            "the text looks like a credential, which never crosses (credential); remove it and ask again",
        ),
        (_, _, Some("canary")) => (
            "blocked",
            "the text carries a planted marker that must not leave its room (canary)",
        ),
        (_, _, Some("gone")) => ("blocked", "the message is no longer there to copy (gone)"),
        (_, _, Some("empty")) => (
            "blocked",
            "the redaction left nothing to post (empty); ask again",
        ),
        (_, _, Some("too-large")) => (
            "blocked",
            "the text to release is larger than a post may be (too-large); ask again",
        ),
        (_, _, Some("sealed-text")) => (
            "blocked",
            "the text starts with the marker of sealed text, which a room that is not sealed cannot keep (sealed-text); reword it and ask again",
        ),
        (_, _, Some("stopped")) => (
            "blocked",
            "you could no longer read the source room or post in the target room when it was released (stopped): the target was closed or paused, you were removed from either room, stopped, no longer a member of the target, or your clearance no longer reaches the source; once you can read the source and post in the target, join the target and ask again",
        ),
        (_, _, Some(_)) => (
            "blocked",
            "a safety rule stopped the text when it was released (floor); reword it and ask again",
        ),
        _ => ("approved", "approved; waiting to be released"),
    }
}

fn post_op(room: &str) -> Operation {
    Operation::Post {
        room: room.into(),
        body: String::new(),
    }
}

#[cfg(test)]
mod category_tests {
    use super::*;

    /// A blocked crossing is stored under the kind of floor that stopped it (#2293).
    #[test]
    fn a_refusal_rule_maps_to_its_category() {
        let of = |rule: &str| {
            category_of(&Error::Refused {
                rule: rule.into(),
                reason: String::new(),
            })
        };
        assert_eq!(of("scrub:acme"), "private-term");
        assert_eq!(of("canary"), "canary");
        assert_eq!(of("credential:token"), "credential");
        assert_eq!(of("room-label"), "floor");
    }
}

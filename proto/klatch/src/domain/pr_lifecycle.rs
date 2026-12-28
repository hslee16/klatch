//! A pull request's lifecycle on the board (DESIGN section 32 item 84, #707). Two log words and one claim:
//! `pr: #N <title>` says the sender opened PR N, a claim on the path `pr:N` is the lease the owner keeps while the
//! PR is open, and `merged: #N` (or releasing the claim with a note that starts with `merged`) says it is over. An
//! open PR with no live `pr:N` claim is an obligation nobody holds. Nothing is stored and nothing is read from the
//! hosting service: the member says what happened, the log keeps it, and the claim table says who holds it now.
//!
//! `merged: #N` ends the PR only from a sender that confirms it (an integrator, the human or a credentialed member,
//! #2034). From anyone else it is a claim: the PR stays open and its line says "merged claimed by NAME, not confirmed".
//! A release note that says merged follows the same rule, applied by the gateway to the releaser (#2118). Only a
//! releaser that could confirm replaces or removes such a note, and a later `pr:` word makes it history (#2443).

use crate::domain::hook::clip;
use crate::domain::parked::span;
use crate::domain::{Attribution, Claim, Message, flat};

/// A message starting with this text says its sender opened a pull request.
pub const PR_PREFIX: &str = "pr:";
/// A message starting with this text says a pull request is over (merged, or closed without merging).
pub const MERGED_PREFIX: &str = "merged:";

/// The prefixes of every word that `open_prs` folds, for a store query that reads only those messages.
pub const PR_WORDS: [&str; 2] = [PR_PREFIX, MERGED_PREFIX];

/// A pull request that nobody said was over, with who holds its claim now (set by the reader).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPr {
    pub number: u64,
    /// The member that said it opened the PR.
    pub opener: String,
    pub title: String,
    /// When the `pr:` word was posted.
    pub ts: i64,
    /// The member holding a live claim on `pr:N`, if any.
    pub holder: Option<String>,
    /// The member who said `merged: #N` without being one that confirms it (#2034); the PR stays open meanwhile.
    pub merged_claim: Option<String>,
    /// When that claim was made (#2845); the board collapses the PR once it is older than `MERGED_COLLAPSE_SECS`.
    pub merged_claim_ts: Option<i64>,
    /// Known only from claims on `pr:N`, which may be a review (#3285): `opener` is then the first claimant, and the
    /// board does not say that member opened it.
    pub claimed_only: bool,
}

/// How long a PR whose merge was only claimed keeps its own line on the board (#2845); after it the board counts it.
pub const MERGED_COLLAPSE_SECS: i64 = 24 * 3600;

impl OpenPr {
    /// A PR said to be open by `opener` at `ts`, held by nobody yet.
    pub fn new(number: u64, opener: &str, title: &str, ts: i64) -> Self {
        Self {
            number,
            opener: opener.into(),
            title: title.into(),
            ts,
            holder: None,
            merged_claim: None,
            merged_claim_ts: None,
            claimed_only: false,
        }
    }

    /// Whether the board counts this PR instead of listing it: its merge was claimed over a day ago (#2845).
    pub fn collapsed(&self, now: i64) -> bool {
        self.merged_claim_ts
            .is_some_and(|ts| crate::domain::secs_between(now, ts) > MERGED_COLLAPSE_SECS)
    }

    /// The claim path that holds this PR.
    pub fn path(&self) -> String {
        format!("pr:{}", self.number)
    }

    /// One line for the board: who holds it, or that it has no owner.
    pub fn line(&self, now: i64) -> String {
        let title = clip(&self.title);
        let state = match &self.holder {
            Some(h) => format!("held by {}", flat(h)),
            None if self.claimed_only => format!(
                "no owner; first claimed by {} {} ago, not ended",
                flat(&self.opener),
                span(now - self.ts)
            ),
            None => format!(
                "open without an owner for {}, opened by {}",
                span(now - self.ts),
                flat(&self.opener)
            ),
        };
        let claim = self
            .merged_claim
            .as_deref()
            .map(|c| format!("; {}", crate::domain::claim_text(c)))
            .unwrap_or_default();
        format!("#{} ({state}{claim}): {title}", self.number)
    }

    /// The line a digest shows for an unowned PR: what it is and what to do about it.
    pub fn obligation(&self, now: i64) -> String {
        let (what, who) = if self.claimed_only {
            (
                "claimed PR, not ended, without an owner",
                "first claimed by",
            )
        } else {
            ("open PR without an owner", "opened by")
        };
        format!(
            "{what}: #{} \"{}\" ({who} {} {} ago); take it with `claim pr:{} --shared`, or release it with --note merged if it is over",
            self.number,
            clip(&self.title),
            flat(&self.opener),
            span(now - self.ts),
            self.number
        )
    }
}

/// The PR number a word names: `N`, `#N` or `PR N`, then the end of the text or a space; and the text after it.
pub(super) fn number_of(text: &str) -> Option<(u64, &str)> {
    let t = text.trim_start();
    let t = t.strip_prefix("PR ").unwrap_or(t).trim_start();
    let t = t.strip_prefix('#').unwrap_or(t);
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    let rest = &t[digits.len()..];
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((digits.parse().ok()?, rest.trim()))
}

/// The line for a sender whose `pr:` or `merged:` post the board will not track (#3023).
/// It reads the line with the same `number_of` as `open_prs`, so the two cannot drift; it says nothing of the text.
pub fn untracked_hint(body: &str) -> Option<&'static str> {
    let (rest, hint) = if let Some(rest) = body.strip_prefix(PR_PREFIX) {
        (
            rest,
            "klatch: posted, but the board does not track this `pr:` line; the form is `pr: #N <title>`, one pull request per post",
        )
    } else {
        (
            body.strip_prefix(MERGED_PREFIX)?,
            "klatch: posted, but the board does not track this `merged:` line; the form is `merged: #N`, one pull request per post",
        )
    };
    number_of(rest).is_none().then_some(hint)
}

/// Whether a release note says the PR is over.
pub fn is_merged_note(note: &str) -> bool {
    note.trim_start().to_lowercase().starts_with("merged")
}

/// When PR `number` was last said to be open by a `pr:` word in `messages`.
pub fn last_opened(messages: &[Message], number: u64) -> Option<i64> {
    messages
        .iter()
        .filter(|m| {
            m.body
                .strip_prefix(PR_PREFIX)
                .and_then(number_of)
                .is_some_and(|(n, _)| n == number)
        })
        .map(|m| m.ts)
        .max()
}

/// The pull request a claim path names: `pr:N`.
pub fn pr_claim_number(path: &str) -> Option<u64> {
    path.strip_prefix("pr:").and_then(|n| n.parse().ok())
}

/// A claim on `pr:N`, live or recorded, says its holder has pull request N open (#3248). For each number no `pr:` word
/// names, the first such claim as the word it replaces, ordered before the log so that a later `merged:` word ends it
/// as usual.
pub fn claimed_words(claims: &[Claim], words: &[Message]) -> Vec<Message> {
    let mut seen: Vec<u64> = Vec::new();
    let mut out = Vec::new();
    for c in claims {
        let Some(number) = pr_claim_number(&c.path) else {
            continue;
        };
        if seen.contains(&number) || last_opened(words, number).is_some() {
            continue;
        }
        seen.push(number);
        out.push(Message {
            id: String::new(),
            seq: 0,
            sender: c.owner.clone(),
            attribution: Attribution::Unattributed,
            label: String::new(),
            body: format!("{PR_PREFIX} #{number} {}", c.reason),
            ts: c.since,
            kind: None,
            payload: None,
            advisory: false,
            directive: false,
            scope: None,
            refs: Vec::new(),
        });
    }
    out
}

/// The pull requests in `messages` that were opened and not ended, oldest first. `confirms` says which `merged:`
/// messages end a PR (the whole message, so its attribution counts and not only its sender's name, #2338); from anyone else it is only recorded on the PR as a claim (#2034). The holder is left unset.
pub fn open_prs(messages: &[Message], confirms: &dyn Fn(&Message) -> bool) -> Vec<OpenPr> {
    let mut ordered: Vec<&Message> = messages.iter().collect();
    ordered.sort_by_key(|m| m.seq);
    let mut prs: Vec<OpenPr> = Vec::new();
    for m in ordered {
        if let Some((number, title)) = m.body.strip_prefix(PR_PREFIX).and_then(number_of) {
            if !prs.iter().any(|p| p.number == number) {
                let mut pr = OpenPr::new(number, &m.sender, title, m.ts);
                // a stored message has a seq from 1: 0 is the word `claimed_words` made from a claim
                pr.claimed_only = m.seq == 0;
                prs.push(pr);
            }
        } else if let Some((number, _)) = m.body.strip_prefix(MERGED_PREFIX).and_then(number_of) {
            if confirms(m) {
                prs.retain(|p| p.number != number);
            } else if let Some(p) = prs.iter_mut().find(|p| p.number == number)
                && p.merged_claim.is_none()
            {
                p.merged_claim = Some(m.sender.clone());
                p.merged_claim_ts = Some(m.ts);
            }
        }
    }
    prs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The senders that confirm a `merged:` word in these tests: the integrator `ivy` and the human.
    fn confirms(who: &str) -> bool {
        who == "ivy" || who == "admin"
    }

    /// `open_prs` with the confirming senders above (this shadows the glob import on purpose).
    fn open_prs(messages: &[Message]) -> Vec<OpenPr> {
        super::open_prs(messages, &|m| confirms(&m.sender))
    }

    fn msg(seq: i64, sender: &str, body: &str, ts: i64) -> Message {
        Message {
            id: format!("id{seq}"),
            seq,
            sender: sender.into(),
            attribution: Attribution::Unattributed,
            label: "public".into(),
            body: body.into(),
            ts,
            kind: None,
            payload: None,
            advisory: false,
            directive: false,
            scope: None,
            refs: Vec::new(),
        }
    }

    fn log(entries: &[(&str, &str)]) -> Vec<Message> {
        entries
            .iter()
            .enumerate()
            .map(|(i, (who, body))| msg(i as i64 + 1, who, body, 100 + i as i64 * 10))
            .collect()
    }

    #[test]
    fn a_pr_word_opens_a_pr_with_its_opener_title_and_time() {
        let prs = open_prs(&log(&[("alice", "pr: #707 claim the pr lifecycle")]));
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].number, 707);
        assert_eq!(prs[0].opener, "alice");
        assert_eq!(prs[0].title, "claim the pr lifecycle");
        assert_eq!(prs[0].ts, 100);
        assert_eq!(prs[0].holder, None);
        assert_eq!(prs[0].path(), "pr:707");
    }

    #[test]
    fn the_number_may_be_written_with_or_without_the_hash_or_as_pr_n() {
        for body in ["pr: 12 t", "pr: #12 t", "pr: PR 12 t", "pr: PR #12 t"] {
            let prs = open_prs(&log(&[("a", body)]));
            assert_eq!(prs.len(), 1, "{body}");
            assert_eq!(prs[0].number, 12, "{body}");
            assert_eq!(prs[0].title, "t", "{body}");
        }
    }

    #[test]
    fn text_that_is_not_a_pr_number_opens_nothing() {
        for body in [
            "pr: soon",
            "pr: 12abc",
            "pr:",
            "pr: #",
            "pull: #12",
            "PR: 12",
        ] {
            assert!(open_prs(&log(&[("a", body)])).is_empty(), "{body}");
        }
    }

    #[test]
    fn a_line_the_board_will_not_track_gets_a_hint_with_the_expected_form() {
        for body in [
            "pr: repo #1 #2 #3 open, checks green",
            "pr: a title (#12)",
            "pr: soon",
            "pr:",
        ] {
            let hint = untracked_hint(body).unwrap_or_else(|| panic!("{body}"));
            assert!(hint.contains("pr: #N <title>"), "{hint}");
            assert!(hint.contains("one pull request per post"), "{hint}");
        }
        for body in ["merged: #1, #2", "merged: the parser fix", "merged:"] {
            let hint = untracked_hint(body).unwrap_or_else(|| panic!("{body}"));
            assert!(hint.contains("merged: #N"), "{hint}");
            assert!(hint.contains("one pull request per post"), "{hint}");
        }
    }

    #[test]
    fn a_tracked_line_and_other_text_get_no_hint() {
        for body in [
            "pr: #7 one",
            "pr: PR 7",
            "pr:7 one",
            "merged: #7",
            "merged: 7 at last",
            "PR: soon",
            " pr: soon",
            "the pr: soon",
            "Merged: it",
            "hello",
        ] {
            assert_eq!(untracked_hint(body), None, "{body}");
        }
    }

    #[test]
    fn a_merged_word_from_a_confirming_sender_ends_the_pr() {
        for who in ["ivy", "admin"] {
            let prs = open_prs(&log(&[
                ("alice", "pr: #7 one"),
                ("alice", "pr: #8 two"),
                (who, "merged: #7"),
            ]));
            assert_eq!(prs.len(), 1, "{who}");
            assert_eq!(prs[0].number, 8);
        }
    }

    #[test]
    fn a_merged_word_from_anyone_else_is_a_claim_that_leaves_the_pr_open_until_a_confirming_word() {
        let prs = open_prs(&log(&[
            ("alice", "pr: #7 one"),
            ("alice", "pr: #8 two"),
            ("bob", "merged: #7"),
            ("carol", "merged: #7"),
            ("bob", "merged: #9"),
        ]));
        assert_eq!(prs.len(), 2);
        // the first claimant is kept, a claim for a PR that is not open changes nothing, and #8 has none
        assert_eq!(prs[0].merged_claim.as_deref(), Some("bob"));
        assert_eq!(prs[1].merged_claim, None);
        assert_eq!(
            prs[0].line(100),
            "#7 (open without an owner for 0m, opened by alice; merged claimed by bob, not confirmed): one"
        );
        assert!(!prs[1].line(100).contains("claimed"));
        let prs = open_prs(&log(&[
            ("alice", "pr: #7 one"),
            ("bob", "merged: #7"),
            ("ivy", "merged: #7"),
        ]));
        assert!(prs.is_empty());
    }

    #[test]
    fn a_claim_never_outlives_a_reopened_pr_and_the_claimant_is_escaped() {
        let prs = open_prs(&log(&[
            ("alice", "pr: #7 one"),
            ("bob", "merged: #7"),
            ("ivy", "merged: #7"),
            ("alice", "pr: #7 again"),
        ]));
        assert_eq!(prs[0].merged_claim, None);
        let prs = open_prs(&log(&[
            ("alice", "pr: #7 one"),
            ("bo\nb\u{1b}[1m", "merged: #7"),
        ]));
        let line = prs[0].line(100);
        assert!(!line.contains('\n') && !line.contains('\u{1b}'), "{line:?}");
    }

    #[test]
    fn a_pr_opened_again_after_it_ended_is_open_again_and_a_repeat_keeps_the_first_opener() {
        let prs = open_prs(&log(&[
            ("alice", "pr: #7 one"),
            ("bob", "pr: #7 one again"),
            ("ivy", "merged: #7"),
            ("carol", "pr: #7 reopened"),
        ]));
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].opener, "carol");
        let prs = open_prs(&log(&[
            ("alice", "pr: #7 one"),
            ("bob", "pr: #7 one again"),
        ]));
        assert_eq!(prs[0].opener, "alice");
        assert_eq!(prs[0].ts, 100);
    }

    #[test]
    fn a_release_note_that_starts_with_merged_says_the_pr_is_over() {
        assert!(is_merged_note("merged"));
        assert!(is_merged_note("  Merged into main"));
        assert!(!is_merged_note("handing off, not merged"));
        assert!(!is_merged_note(""));
    }

    #[test]
    fn the_board_line_says_who_holds_the_pr_or_that_it_has_no_owner() {
        let mut pr = open_prs(&log(&[("alice", "pr: #7 one")])).remove(0);
        assert_eq!(
            pr.line(100 + 7200),
            "#7 (open without an owner for 2h, opened by alice): one"
        );
        pr.holder = Some("bob".into());
        assert_eq!(pr.line(500), "#7 (held by bob): one");
        let o = pr.obligation(100 + 7200);
        assert!(o.contains("open PR without an owner: #7"), "{o}");
        assert!(o.contains("claim pr:7 --shared"), "{o}");
    }
}

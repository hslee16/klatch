//! Offers and member status, derived from the message log like asks (DESIGN section 25.5). An offer is a
//! message starting `offering:`; it stays current until its sender withdraws it (`withdrawn:`), says
//! `status: done`, or it is older than the backstop lifetime. The gateway also drops an offer whose sender has
//! not been seen for a while (DESIGN section 25.8).

mod asks;
mod decisions;
mod directives;
mod goal_lint;
mod goal_path;
mod goals;
mod handoff;
mod members;
mod offers;
mod part_watch;
mod questions;
pub use questions::line as question_line;
mod prs;
mod queue;
mod tasks;

use crate::domain::{OpenAsk, flat};
pub use directives::{DIRECTIVE_PREFIX, DIRECTIVE_WORDS, Directive, directives, is_directive};
pub use goal_lint::{goal_shapes, lint_goal};
pub use goal_path::{
    GoalTimes, Link, PartTimes, PathReport, critical_path, goal_times, render_path,
};
pub use goals::{
    GOAL_PREFIX, Goal, PART_DONE_PREFIX, PART_PREFIX, Part, PartState, goal_body, open_goals,
    part_body, part_done_body,
};
pub use handoff::{HandoffChain, HandoffWord, handoff_chain};
pub use members::{
    BoardMember, MEMBER_ACTIVE_SECS, MEMBER_RETENTION_SECS, MemberStatus, STATUS_PREFIX, age_hm,
    age_phrase, ask_reach_note, dm_wake_note, is_quiet, nudge_skipped_note, render_who,
    render_who_json, render_who_probed, short_dir_name, statuses,
};
pub use offers::{OFFER_PREFIX, OFFER_TTL_SECS, Offer, WITHDRAW_PREFIX, current_offers, is_offer};
pub use part_watch::{PartStep, PartWatch};

/// The most entries the board lists per section; the rest are counted.
pub const BOARD_LIST_LIMIT: usize = 20;
/// The reader's clock: seconds since the epoch. A type of its own so the age helpers cannot be handed some other
/// number, and so an age is never negative when the reader's clock is behind the writer's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Now(i64);

impl Now {
    /// Whole seconds since `then`, never negative.
    fn since(self, then: i64) -> i64 {
        crate::domain::secs_between(self.0, then)
    }
}

/// The current state of a room derived from its log: open asks, current offers and members.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Board {
    pub room: String,
    pub asks: Vec<OpenAsk>,
    /// The numbers of the open `decision:` asks with no answer recorded from a user prompt (#3253).
    pub waiting_on_user: Vec<crate::domain::Message>,
    /// Open questions (#2767), unanswered ones first when drawn; never counted as open asks.
    pub questions: Vec<crate::domain::OpenQuestion>,
    pub offers: Vec<Offer>,
    pub members: Vec<BoardMember>,
    /// Members not seen for over `MEMBER_ACTIVE_SECS`, counted instead of listed.
    pub stale_members: usize,
    /// Open durable tasks (working, checkpoint, handoff), with owners that are gone marked orphaned.
    pub tasks: Vec<crate::domain::Task>,
    /// The room's open goals with their parts (#3054); empty when nobody stated a goal.
    pub goals: Vec<Goal>,
    /// The timestamps of every goal, finished ones too (#3061), for `klatch goal-path`.
    pub goal_times: Vec<GoalTimes>,
    /// Pull requests said to be open (item 84), with who holds each one's `pr:N` claim, if anyone.
    pub prs: Vec<crate::domain::OpenPr>,
    /// The merge queue (#864): PRs said to be ready and how the integrator says each one is going.
    pub queue: Vec<crate::domain::QueueEntry>,
    /// The member holding the `merge:main` claim now, if any.
    pub merge_holder: Option<String>,
    /// The integrator's halt (#1094), while no later integrator word says it is running again.
    pub halt: Option<crate::domain::Halt>,
    /// Members whose session ended (status done) (#2846): an unclaimed ask of one is marked after an hour and leaves
    /// the board after a day, like an orphaned task of one. Set by the reader.
    pub ended: Vec<String>,
    /// Draw every entry, also the ones that left the board by age (`board --all`).
    pub all: bool,
    /// The owner opted the room into facts-first briefings (#3057).
    pub facts_first: bool,
    /// Recent `directive:` posts of coordinating roles and their answers (#3063).
    pub directives: Vec<Directive>,
}

/// How long an unclaimed ask of an ended asker waits before the board says "asker gone" (#2846).
pub const ASKER_GONE_AFTER_SECS: i64 = 3600;
/// How long such an ask, or an orphaned task of an ended member, stays on the board; `board --all` lists it after.
pub const GONE_EXPIRES_SECS: i64 = 24 * 3600;

impl Board {
    /// The ask's asker has ended and nobody claimed it.
    fn asker_gone(&self, a: &OpenAsk) -> bool {
        !a.claimed && self.ended.contains(&a.sender)
    }

    /// The board leaves out this ask by age (#2846): its asker is gone and it is over a day old.
    pub(crate) fn ask_expired(&self, a: &OpenAsk, now: i64) -> bool {
        self.asker_gone(a) && self.old_for_the_board(a.ts, now)
    }

    /// Old enough to leave out of a board that does not list all.
    pub(crate) fn old_for_the_board(&self, ts: i64, now: i64) -> bool {
        !self.all && crate::domain::secs_between(now, ts) > GONE_EXPIRES_SECS
    }

    /// The board leaves out this task by age: orphaned, its owner ended, and no word for over a day.
    pub(crate) fn task_expired(&self, t: &crate::domain::Task, now: i64) -> bool {
        !self.all
            && t.orphaned
            && self.ended.contains(&t.owner)
            && crate::domain::secs_between(now, t.last) > GONE_EXPIRES_SECS
    }
}

/// A section heading, with a line naming the section when it is empty so a reader can see there is nothing.
fn section(out: &mut String, heading: &str, empty: Option<&str>) {
    out.push_str(heading);
    out.push('\n');
    if let Some(none) = empty {
        out.push_str(&format!("  {none}\n"));
    }
}

/// A section that exists only when it has lines, bounded like the others.
fn render_list(out: &mut String, heading: &str, lines: &[String], what: &str) {
    if lines.is_empty() {
        return;
    }
    section(out, heading, None);
    for line in lines.iter().take(BOARD_LIST_LIMIT) {
        out.push_str(&format!("  {line}\n"));
    }
    more(out, lines.len(), what);
}

/// How one section of the board is drawn into the text.
type Render = fn(&Board, Now, &mut String);

/// The sections of the board text, in the order they print. To add a section: put its renderer in a new file next to
/// this one (a `pub(super) fn render(board, now, out)`), declare the module above, and add one line here. A section
/// that needs data the `Board` does not carry also adds a field to `Board` and one line where the gateway fills it
/// (`gateway/gateway/board/mod.rs`).
const SECTIONS: &[Render] = &[
    directives::render,
    decisions::render,
    asks::render,
    questions::render,
    offers::render,
    goals::render,
    tasks::render,
    prs::render,
    queue::render,
    members::render,
];

/// The board as text for a person or an agent: one bounded line per entry, with ask and offer text treated
/// as data. Empty sections are named so a reader can see there is nothing.
pub fn render_board(board: &Board, now: i64) -> String {
    render_board_within(board, now, crate::domain::budget::BOARD_MAX_BYTES)
}

/// The board as `render_board` draws it, with every pull request listed, also the ones whose claimed merge it
/// would count in one line (#2845): what `board --all` shows.
pub fn render_board_all(board: &Board, now: i64) -> String {
    let mut all = board.clone();
    all.all = true;
    for pr in &mut all.prs {
        pr.merged_claim_ts = None;
    }
    render_board(&all, now)
}

/// The board text cut to at most `cap` bytes (#1162). The cut drops entry lines (the indented ones) from the end and
/// keeps every header line, so each section is still named; a last line counts the entries left out and says nothing
/// else about them. Headers and that line are kept even when they alone exceed a tiny `cap`.
pub fn render_board_within(board: &Board, now: i64, cap: usize) -> String {
    let now = Now(now);
    let mut out = format!("[board {}]\n", flat(&board.room));
    for render in SECTIONS {
        render(board, now, &mut out);
    }
    if out.len() <= cap {
        return out;
    }
    let is_entry = |l: &str| l.starts_with(' ');
    let trailer = |n: usize| {
        format!("  [{n} more board entries not shown; the board text is capped at {cap} bytes]\n")
    };
    let lines: Vec<&str> = out.split_inclusive('\n').collect();
    let headers: usize = lines.iter().filter(|l| !is_entry(l)).map(|l| l.len()).sum();
    let mut room = cap.saturating_sub(headers + trailer(lines.len()).len());
    let (mut kept, mut dropped) = (String::new(), 0usize);
    for l in lines {
        if !is_entry(l) {
            kept.push_str(l);
        } else if dropped == 0 && l.len() <= room {
            room -= l.len();
            kept.push_str(l);
        } else {
            dropped += 1;
        }
    }
    kept.push_str(&trailer(dropped));
    kept
}

/// A line saying how many entries of a section were not listed.
fn more(out: &mut String, total: usize, what: &str) {
    if total > BOARD_LIST_LIMIT {
        out.push_str(&format!("  and {} more {what}\n", total - BOARD_LIST_LIMIT));
    }
}

/// The prefixes of every word that `statuses` and `current_offers` fold, for a store query that reads only those
/// messages at any depth (#731).
pub const BOARD_WORDS: [&str; 6] = [
    OFFER_PREFIX,
    WITHDRAW_PREFIX,
    STATUS_PREFIX,
    GOAL_PREFIX,
    PART_PREFIX,
    PART_DONE_PREFIX,
];

#[cfg(test)]
mod tests;

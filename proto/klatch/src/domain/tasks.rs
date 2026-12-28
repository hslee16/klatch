//! Durable tasks (DESIGN section 29 item 7, section 32 item 48): work that outlives a session, derived from the log
//! like asks and offers. Four words: `working: <what>` starts or renews a task, `checkpoint: <state needed to
//! resume>` records where it stands (the latest wins), `handoff: <task> to <member>` gives it to another member and
//! `finished: <task>` ends it. A task is keyed by its owner and a short title; nothing is stored.

use crate::domain::parked::span;
use crate::domain::text::whole_pieces;
use crate::domain::{Message, body_pieces, flat, valid_name};

/// A message starting with this text starts or renews its sender's task.
pub const WORKING_PREFIX: &str = "working:";
/// A message starting with this text records the state needed to resume a task.
pub const CHECKPOINT_PREFIX: &str = "checkpoint";
/// A message starting with this text gives a task to another member.
pub const HANDOFF_PREFIX: &str = "handoff:";
/// A message starting with this text ends a task.
pub const FINISHED_PREFIX: &str = "finished";
/// The prefixes of every word that `open_tasks` folds, for a store query that reads only those messages.
pub const TASK_WORDS: [&str; 4] = [
    WORKING_PREFIX,
    CHECKPOINT_PREFIX,
    HANDOFF_PREFIX,
    FINISHED_PREFIX,
];
/// The longest title:the text before the first colon, or this many characters.
pub const TITLE_MAX_CHARS: usize = 60;
/// How long after its last word a task keeps its owner from being pruned. A task whose owner went away for good
/// stays visible as orphaned from the log, but must not hold the owner's rows forever.
pub const TASK_HOLD_SECS: i64 = 7 * 86_400;

/// The latest recorded state of a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub text: String,
    pub ts: i64,
}

/// A task nobody has finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub owner: String,
    pub title: String,
    /// What the owner said it works on (the text after `working:`).
    pub what: String,
    pub started: i64,
    /// The time of the latest word about it (a renewal, a checkpoint or a handoff).
    pub last: i64,
    pub checkpoint: Option<Checkpoint>,
    /// The machine checkpoint a hook wrote for the owner (#1408), shown beneath the owner's own checkpoint, which wins.
    /// Set by the reader; the fold of messages leaves it `None`.
    pub machine: Option<Checkpoint>,
    /// Set by the reader: the owner declared no task, and this one stands only for its machine checkpoint.
    pub undeclared: bool,
    /// The member that handed it over, if it was handed over.
    pub from: Option<String>,
    /// Set by the reader: the owner is gone (not present, not parked, holds nothing), so the task waits for someone.
    pub orphaned: bool,
}

fn flatten(s: &str) -> String {
    pieces_of(s).concat()
}

/// `s` on one line with runs of space collapsed, then escaped as a message body is (#2352), as `body_pieces`.
fn pieces_of(s: &str) -> Vec<String> {
    let one = flat(s).split_whitespace().collect::<Vec<_>>().join(" ");
    body_pieces(&one)
}

/// `s` on one line, cut to 200 characters unless `full`; an escape is kept whole or dropped.
fn clipped(s: &str, full: bool) -> String {
    let max = if full { usize::MAX } else { 200 };
    match whole_pieces(pieces_of(s), max) {
        (text, false) => text,
        (cut, true) => format!("{cut}..."),
    }
}

impl Task {
    /// The first note of a line: how long the task has run, or why it is not running.
    fn standing_notes(&self, now: i64) -> Vec<String> {
        match (self.undeclared, self.orphaned) {
            (true, true) => vec!["no task declared".into(), "orphaned".into()],
            (true, false) => vec!["no task declared".into()],
            (false, true) => vec![format!("orphaned, last word {} ago", span(now - self.last))],
            (false, false) => vec![format!("working {}", span(now - self.started))],
        }
    }

    /// One line for the board or `klatch tasks`. `full` keeps the whole checkpoint instead of a clipped one.
    pub fn line(&self, now: i64, full: bool) -> String {
        let mut notes = self.standing_notes(now);
        if let Some(from) = &self.from {
            notes.push(format!("handed over by {}", flatten(from)));
        }
        if let Some(c) = &self.checkpoint {
            let said = clipped(&c.text, full);
            notes.push(format!("checkpoint {} ago: {said}", span(now - c.ts)));
        }
        if let Some(c) = &self.machine {
            let mark = crate::domain::MACHINE_MARK;
            let said = clipped(&c.text, full);
            notes.push(format!("{mark} {} ago: {said}", span(now - c.ts)));
        }
        format!(
            "{}: {} ({})",
            flatten(&self.owner),
            flatten(&self.title),
            notes.join(", ")
        )
    }
}

/// The title of a task from the text after `working:`: `#N` for an ask number, else the text before the first colon
/// (or the first `TITLE_MAX_CHARS` characters).
fn title_of(what: &str) -> String {
    let what = what.trim();
    if let Some(rest) = what.strip_prefix('#') {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return format!("#{digits}");
        }
    }
    let head = what.split(':').next().unwrap_or(what).trim();
    head.chars().take(TITLE_MAX_CHARS).collect()
}

/// The index of `owner`'s task a word names: by title (any case), by `#N`, or the latest when nothing is named.
fn find(tasks: &[Task], owner: &str, name: &str) -> Option<usize> {
    let name = name.trim();
    let mut mine = tasks.iter().enumerate().filter(|(_, t)| t.owner == owner);
    if name.is_empty() {
        return mine.max_by_key(|(i, t)| (t.last, *i)).map(|(i, _)| i);
    }
    let want = title_of(name).to_lowercase();
    mine.find(|(_, t)| t.title.to_lowercase() == want)
        .map(|(i, _)| i)
}

/// The text after a word that may carry `#N` before its colon: `checkpoint #12: x` gives (`#12`, `x`).
fn numbered<'a>(body: &'a str, prefix: &str) -> Option<(String, &'a str)> {
    let rest = body.strip_prefix(prefix)?;
    if let Some(r) = rest.strip_prefix(':') {
        return Some((String::new(), r.trim()));
    }
    let r = rest.strip_prefix(" #")?;
    let n: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
    let after = r[n.len()..]
        .strip_prefix(':')
        .or(if prefix == FINISHED_PREFIX {
            Some(&r[n.len()..])
        } else {
            None
        })?;
    (!n.is_empty()).then(|| (format!("#{n}"), after.trim()))
}

/// Whether `body` is a `finished:` line (also `finished #N`).
pub fn is_finished_line(body: &str) -> bool {
    numbered(body, FINISHED_PREFIX).is_some()
}

/// `working: WHAT`: start a task, or renew the one the title names.
fn start(tasks: &mut Vec<Task>, what: &str, m: &Message) {
    let who = m.sender.as_str();
    let what = what.trim();
    let title = title_of(what);
    if title.is_empty() {
        return;
    }
    match find(tasks, who, &title) {
        Some(i) => {
            tasks[i].what = what.to_string();
            tasks[i].last = m.ts;
        }
        None => tasks.push(Task {
            owner: who.into(),
            title,
            what: what.to_string(),
            started: m.ts,
            last: m.ts,
            checkpoint: None,
            machine: None,
            undeclared: false,
            from: None,
            orphaned: false,
        }),
    }
}

/// `checkpoint: STATE`: record the state of the task the name picks.
fn checkpoint(tasks: &mut [Task], name: &str, state: &str, m: &Message) {
    if let Some(i) = find(tasks, &m.sender, name) {
        tasks[i].checkpoint = Some(Checkpoint {
            text: state.to_string(),
            ts: m.ts,
        });
        tasks[i].last = m.ts;
    }
}

/// `handoff: NAME to MEMBER`: the task changes owner, replacing a task of the same title the new owner has.
fn hand_over(tasks: &mut Vec<Task>, rest: &str, m: &Message) {
    let who = m.sender.as_str();
    let Some((name, to)) = rest.rsplit_once(" to ") else {
        return;
    };
    let to = to.trim();
    let Some(i) = find(tasks, who, name).filter(|_| valid_name(to) && to != who) else {
        return;
    };
    let mut t = tasks.remove(i);
    tasks.retain(|o| !(o.owner == to && o.title == t.title));
    t.from = Some(t.owner.clone());
    t.owner = to.to_string();
    t.last = m.ts;
    tasks.push(t);
}

/// `finished: NAME`: the task ends. Text that names no task of the owner still ends the owner's one open task
/// (#2795), since only one thing can be meant; a `#N` that matches nothing stays strict, and so does an owner with
/// two or more tasks.
fn finish(tasks: &mut Vec<Task>, who: &str, name: &str) {
    if let Some(i) = find(tasks, who, name) {
        tasks.remove(i);
        return;
    }
    if name.trim().starts_with('#') {
        return;
    }
    let mut mine = tasks.iter().enumerate().filter(|(_, t)| t.owner == who);
    if let (Some((i, _)), None) = (mine.next(), mine.next()) {
        tasks.remove(i);
    }
}

/// Fold one message into the tasks.
fn apply(tasks: &mut Vec<Task>, m: &Message) {
    let (who, body) = (m.sender.as_str(), m.body.as_str());
    if let Some(what) = body.strip_prefix(WORKING_PREFIX) {
        start(tasks, what, m);
    } else if let Some((name, state)) = numbered(body, CHECKPOINT_PREFIX) {
        checkpoint(tasks, &name, state, m);
    } else if let Some(rest) = body.strip_prefix(HANDOFF_PREFIX) {
        hand_over(tasks, rest, m);
    } else if let Some((name, rest)) = numbered(body, FINISHED_PREFIX) {
        finish(tasks, who, if name.is_empty() { rest } else { &name });
    }
}

/// The open tasks in `messages`, oldest first.
pub fn open_tasks(messages: &[Message]) -> Vec<Task> {
    let mut ordered: Vec<&Message> = messages.iter().collect();
    ordered.sort_by_key(|m| m.seq);
    let mut tasks: Vec<Task> = Vec::new();
    for m in ordered {
        apply(&mut tasks, m);
    }
    tasks.sort_by_key(|t| t.started);
    tasks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Attribution;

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

    fn tasks(log: &[(&str, &str)]) -> Vec<Task> {
        let messages: Vec<Message> = log
            .iter()
            .enumerate()
            .map(|(i, (who, body))| msg(i as i64 + 1, who, body, 100 * (i as i64 + 1)))
            .collect();
        open_tasks(&messages)
    }

    /// #2352: a task line is shown on a terminal and to a model, so it follows the body rule (#1803).
    #[test]
    fn a_task_line_escapes_hidden_characters_and_controls() {
        let t = Task {
            owner: "alice".into(),
            title: "t\u{202e}i\u{1b}[2J".into(),
            what: "t".into(),
            started: 0,
            last: 5,
            checkpoint: Some(Checkpoint {
                text: "c\u{e0041}p \u{2764}\u{fe0f}\nnext".into(),
                ts: 5,
            }),
            machine: Some(Checkpoint {
                text: "m\u{200b}c".into(),
                ts: 5,
            }),
            undeclared: false,
            from: None,
            orphaned: false,
        };
        for full in [false, true] {
            let line = t.line(10, full);
            for hidden in ['\u{202e}', '\u{1b}', '\u{e0041}', '\u{200b}', '\n'] {
                assert!(!line.contains(hidden), "{line:?}");
            }
            for shown in [
                "t\\u{202e}i [2J",
                "c\\u{e0041}p \u{2764}\u{fe0f} next",
                "m\\u{200b}c",
            ] {
                assert!(line.contains(shown), "{shown}: {line:?}");
            }
        }
    }

    #[test]
    fn a_cut_checkpoint_never_splits_an_escape() {
        let said = clipped(&format!("{}\u{202e}tail", "x".repeat(196)), false);
        assert_eq!(said, format!("{}...", "x".repeat(196)));
    }

    #[test]
    fn working_starts_a_task_a_checkpoint_records_state_and_finished_ends_it() {
        let t = tasks(&[
            ("alice", "working: nightly build: watching the pipeline"),
            ("alice", "checkpoint: build 41 queued, resume at step 3"),
            ("alice", "checkpoint: build 41 green, resume at step 4"),
        ]);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].owner, "alice");
        assert_eq!(t[0].title, "nightly build");
        assert_eq!(t[0].started, 100);
        assert_eq!(t[0].last, 300);
        let c = t[0].checkpoint.as_ref().unwrap();
        assert_eq!(
            (c.text.as_str(), c.ts),
            ("build 41 green, resume at step 4", 300)
        );
        let done = tasks(&[
            ("alice", "working: nightly build"),
            ("alice", "finished: nightly build"),
        ]);
        assert!(done.is_empty());
    }

    #[test]
    fn renewing_keeps_the_checkpoint_and_a_task_is_keyed_by_owner_and_title() {
        let t = tasks(&[
            ("alice", "working: migration"),
            ("alice", "checkpoint: half done"),
            ("alice", "working: migration"),
            ("bob", "working: migration"),
        ]);
        assert_eq!(t.len(), 2, "same title, different owner");
        let a = t.iter().find(|t| t.owner == "alice").unwrap();
        assert_eq!(a.checkpoint.as_ref().unwrap().text, "half done");
        assert_eq!(a.last, 300, "the renewal moved the latest word");
        assert_eq!(a.started, 100);
    }

    #[test]
    fn a_checkpoint_goes_to_the_latest_task_or_to_the_one_named_by_ask_number() {
        let t = tasks(&[
            ("alice", "working: #12 the review"),
            ("alice", "working: docs sweep"),
            ("alice", "checkpoint: chapter 2"),
            ("alice", "checkpoint #12: comments 1 to 7 done"),
        ]);
        let by = |title: &str| t.iter().find(|t| t.title == title).unwrap();
        assert_eq!(
            by("docs sweep").checkpoint.as_ref().unwrap().text,
            "chapter 2"
        );
        assert_eq!(
            by("#12").checkpoint.as_ref().unwrap().text,
            "comments 1 to 7 done"
        );
        assert!(tasks(&[("alice", "checkpoint: nothing to attach to")]).is_empty());
    }

    #[test]
    fn finished_names_a_title_a_number_or_nothing_for_the_latest_and_only_the_owner_ends_it() {
        let t = tasks(&[
            ("alice", "working: one"),
            ("alice", "working: #7 two"),
            ("alice", "working: three"),
            ("bob", "finished: one"),
            ("alice", "finished: ONE"),
            ("alice", "finished #7"),
        ]);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].title, "three");
        assert!(
            tasks(&[("alice", "working: x"), ("alice", "finished:")]).is_empty(),
            "an empty name ends the latest"
        );
    }

    #[test]
    fn a_finished_line_with_other_text_ends_the_only_open_task_of_its_owner() {
        let t = tasks(&[
            (
                "alice",
                "working: releasing backend v1 then v2; hold deploys",
            ),
            ("bob", "working: other"),
            ("alice", "finished: backend v2 live, all checks green"),
        ]);
        assert_eq!(t.len(), 1, "{t:?}");
        assert_eq!(t[0].owner, "bob");
    }

    #[test]
    fn a_finished_line_with_unmatched_text_ends_nothing_when_the_owner_has_two_tasks_or_names_a_number()
     {
        let two = tasks(&[
            ("alice", "working: one"),
            ("alice", "working: two"),
            ("alice", "finished: something else"),
        ]);
        assert_eq!(two.len(), 2);
        let numbered = tasks(&[("alice", "working: one"), ("alice", "finished #9")]);
        assert_eq!(
            numbered.len(),
            1,
            "an unmatched number is explicit and stays strict"
        );
        let other = tasks(&[("alice", "working: one"), ("bob", "finished: whatever")]);
        assert_eq!(other.len(), 1, "only the owner ends it");
    }

    #[test]
    fn a_handoff_moves_the_task_with_its_checkpoint_to_the_receiver() {
        let t = tasks(&[
            ("alice", "working: nightly build"),
            ("alice", "checkpoint: resume at step 4"),
            ("alice", "handoff: nightly build to bob"),
        ]);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].owner, "bob");
        assert_eq!(t[0].from.as_deref(), Some("alice"));
        assert_eq!(t[0].checkpoint.as_ref().unwrap().text, "resume at step 4");
        assert_eq!(t[0].last, 300);
        let t = tasks(&[
            ("alice", "working: x"),
            ("alice", "handoff: x to not a name!"),
            ("bob", "handoff: x to carol"),
        ]);
        assert_eq!(
            t[0].owner, "alice",
            "a bad name or a stranger moves nothing"
        );
        let t = tasks(&[
            ("alice", "working: x"),
            ("alice", "handoff: x to bob"),
            ("bob", "finished: x"),
        ]);
        assert!(t.is_empty(), "the receiver can finish it");
    }

    #[test]
    fn a_task_line_shows_its_state_and_age_and_marks_an_orphan() {
        let mut t = tasks(&[
            ("alice", "working: nightly build"),
            ("alice", "checkpoint: resume at step 4"),
        ])
        .remove(0);
        let line = t.line(200 + 7200, false);
        assert!(
            line.contains("alice")
                && line.contains("nightly build")
                && line.contains("checkpoint 2h ago: resume at step 4"),
            "{line}"
        );
        assert!(!line.contains("orphaned"));
        t.orphaned = true;
        let line = t.line(200 + 3 * 86_400, false);
        assert!(
            line.contains("orphaned") && line.contains("last word 3d ago"),
            "{line}"
        );
        t.checkpoint.as_mut().unwrap().text = "x".repeat(500);
        assert!(t.line(300, false).chars().count() < 300);
        assert!(t.line(300, true).contains(&"x".repeat(500)));
        t.checkpoint.as_mut().unwrap().text = "a\nb".into();
        assert!(
            !t.line(300, true).contains('\n'),
            "a checkpoint stays on one line"
        );
    }
}

//! Questions (#2767): a light post kind apart from asks.
use crate::domain::asks::Named;
use crate::domain::{ASK_PREFIX, Attribution, Message, answer_target, closed_target, valid_name};

pub const QUESTION_PREFIX: &str = "question:";
/// A question with no answer after this long shows as unanswered (a display state, not a transition).
pub const QUESTION_QUIET_SECS: i64 = 600;
/// A question with no answer after this long is no longer open (listed only by `klatch questions --all`).
pub const QUESTION_OPEN_SECS: i64 = 86_400;
/// The prefixes of every word `open_questions` folds: the question, its answer and close, and the ask that promotes it.
pub const QUESTION_WORDS: [&str; 4] = [QUESTION_PREFIX, "answer to #", "closed #", ASK_PREFIX];

/// The marker a promoting ask ends with: `(from question #N)`.
const FROM_OPEN: &str = "(from question #";

/// The longest topic word.
const TOPIC_MAX: usize = 32;

pub fn is_question(body: &str) -> bool {
    body.starts_with(QUESTION_PREFIX)
}

/// A topic: one word of `a-z 0-9 _ . -`, up to 32 characters.
pub fn valid_topic(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= TOPIC_MAX
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'))
}

/// The parts of a question body `question: [@MEMBER] [topic:WORD] TEXT`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestionText {
    pub to: Option<String>,
    pub topic: Option<String>,
    pub text: String,
}

pub fn parse_question(body: &str) -> Option<QuestionText> {
    let mut rest = body.strip_prefix(QUESTION_PREFIX)?.trim_start();
    let mut out = QuestionText::default();
    let next = |rest: &mut &str| -> Option<String> {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = rest[..end].to_string();
        *rest = rest[end..].trim_start();
        Some(word)
    };
    let peek = |rest: &str| rest.split_whitespace().next().map(str::to_string);
    if let Some(w) = peek(rest)
        && let Some(name) = w.strip_prefix('@')
        && valid_name(name)
    {
        out.to = Some(name.to_string());
        next(&mut rest);
    }
    if let Some(w) = peek(rest)
        && let Some(topic) = w.strip_prefix("topic:")
        && valid_topic(topic)
    {
        out.topic = Some(topic.to_string());
        next(&mut rest);
    }
    out.text = rest.to_string();
    Some(out)
}

/// The body `klatch question` posts.
pub fn question_body(to: Option<&str>, topic: Option<&str>, text: &str) -> String {
    let mut body = QUESTION_PREFIX.to_string();
    if let Some(to) = to {
        body.push_str(&format!(" @{to}"));
    }
    if let Some(topic) = topic {
        body.push_str(&format!(" topic:{topic}"));
    }
    body.push(' ');
    body.push_str(text.trim());
    body
}

/// The question number in an ask that ends `(from question #N)` (#2767): the ask promotes that question.
pub fn promoted_from(body: &str) -> Option<i64> {
    let rest = body.strip_prefix(ASK_PREFIX)?.trim_end();
    let tail = &rest[rest.rfind(FROM_OPEN)? + FROM_OPEN.len()..];
    tail.strip_suffix(')')?.parse().ok()
}

/// A question nobody has answered, closed or promoted (or, with `all`, also one past the open window).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenQuestion {
    pub seq: i64,
    pub sender: String,
    pub text: String,
    pub ts: i64,
    pub topic: Option<String>,
    pub to: Option<String>,
    /// The ask that promoted it: set only in the full list, since a promoted question leaves the open ones.
    pub promoted_to: Option<i64>,
    /// What the asker pointed the question at (`--ref`, #1318): data beside the question, never read from its text.
    pub refs: Vec<crate::domain::AskRef>,
}

impl OpenQuestion {
    /// Older than the quiet period with no answer or close.
    pub fn unanswered(&self, now: i64) -> bool {
        now - self.ts >= QUESTION_QUIET_SECS
    }

    /// Whether `member` may promote it: the asker, or the addressee.
    pub fn may_promote(&self, member: &str) -> bool {
        self.sender == member || self.to.as_deref() == Some(member)
    }
}

/// The order a list of questions is shown in: the unanswered first, then oldest first.
pub fn sort_questions(open: &mut [OpenQuestion], now: i64) {
    open.sort_by_key(|q| (!q.unanswered(now), q.ts, q.seq));
}

/// Whether `m` speaks as the asker of `q` (#2857, R8): the same name, and when the question was posted by a verified
/// sender, a verified sender too. A typed name that only matches a verified asker's name does not close or promote it.
fn same_asker(q: &Message, m: &Message) -> bool {
    m.sender == q.sender
        && (q.attribution != Attribution::Verified || m.attribution == Attribution::Verified)
}

/// The questions in `messages` nobody has answered or closed, oldest first. An answer is `answer to #N:` from
/// someone other than the asker; a close is `closed #N` from the asker; both must come after the question (#2380).
/// A question is promoted by the first later ask ending `(from question #N)` from its asker or addressee. Without
/// `all`, a promoted question and one older than `QUESTION_OPEN_SECS` are left out.
pub fn open_questions(messages: &[Message], now: i64, all: bool) -> Vec<OpenQuestion> {
    let mut qs: Vec<&Message> = messages.iter().filter(|m| is_question(&m.body)).collect();
    qs.sort_by_key(|m| m.seq);
    let named = Named::of(messages);
    qs.into_iter()
        .map(|q| (q, named.after(q)))
        .filter(|(q, words)| {
            !words.iter().any(|m| {
                (m.sender != q.sender && answer_target(&m.body) == Some(q.seq))
                    || (same_asker(q, m) && closed_target(&m.body) == Some(q.seq))
            })
        })
        .filter_map(|(q, words)| {
            let parts = parse_question(&q.body)?;
            let promoted_to = words
                .iter()
                .filter(|m| {
                    promoted_from(&m.body) == Some(q.seq)
                        && (same_asker(q, m) || parts.to.as_deref() == Some(m.sender.as_str()))
                })
                .map(|m| m.seq)
                .min();
            let open = promoted_to.is_none() && now - q.ts < QUESTION_OPEN_SECS;
            (all || open).then(|| OpenQuestion {
                seq: q.seq,
                sender: q.sender.clone(),
                text: parts.text,
                ts: q.ts,
                topic: parts.topic,
                to: parts.to,
                promoted_to,
                refs: Vec::new(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;

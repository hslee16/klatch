//! The ask section of the usage report (#1377): asks created in the window, answered, closed, scoped and referenced.
//! Of a body, at most the first 48 characters are read, matched and dropped.

use super::{LIVE, has, one, rows};
use crate::domain::{
    AskCounts, CloseOutcome, StatsOptions, answer_target, close_counts, close_outcome,
    closed_target, handoff_chain, is_ask, median_and_p90, reopen_target, still_ended, vocab,
};
use crate::domain::{Counts, HandoffChain, HandoffWord, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The characters of a body the ask fold may read.
const ASK_PREFIX_CHARS: usize = 48;

/// An ask is named by its room and the sequence number of its message.
type AskKey = (String, i64);

/// One message that starts with an ask word: where it is, who sent it, when, under which label, and its first words.
struct AskWord {
    room: String,
    seq: i64,
    sender: String,
    ts: i64,
    label: String,
    text: String,
}

fn ask_words(conn: &Connection, o: &StatsOptions) -> Result<Vec<AskWord>> {
    rows(
        conn,
        &format!(
            "SELECT room,seq,sender,ts,label,substr(body,1,{ASK_PREFIX_CHARS}) FROM messages \
             WHERE kind IS NOT 'archived' AND (?1 IS NULL OR room=?1) AND ?2>=0 \
             AND (body LIKE 'seeking:%' OR body LIKE 'answer to #%' OR body LIKE 'closed #%' OR body LIKE 'reopen #%') ORDER BY room,seq"
        ),
        o,
        |r| {
            Ok(AskWord {
                room: r.get(0)?,
                seq: r.get(1)?,
                sender: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ts: r.get(3)?,
                label: r.get(4)?,
                text: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            })
        },
    )
}

/// An ask created in the window: its asker, its time and its first words (the class is read from them).
type Created = HashMap<AskKey, (String, i64, String)>;

/// The asks created in the window, each with its asker, its time and its first words.
fn created_asks(words: &[AskWord], sealed: &HashSet<String>, since: i64) -> Created {
    words
        .iter()
        .filter(|w| !sealed.contains(&w.label) && is_ask(&w.text) && w.ts >= since)
        .map(|w| {
            (
                (w.room.clone(), w.seq),
                (w.sender.clone(), w.ts, w.text.clone()),
            )
        })
        .collect()
}

/// The ask this message answers, and the seconds from the ask to it, when someone other than the asker answers later.
fn answer_delay(w: &AskWord, created: &Created) -> Option<(AskKey, i64)> {
    let n = answer_target(&w.text)?;
    let key = earlier_ask(w, n)?;
    let (asker, at, _) = created.get(&key)?;
    let delay = (w.ts - *at).max(0);
    (w.sender != *asker).then_some((key, delay))
}

/// The ask `n` of this message's room, when the message was posted after it: no earlier word counts (#2380).
fn earlier_ask(w: &AskWord, n: i64) -> Option<AskKey> {
    (w.seq > n).then(|| (w.room.clone(), n))
}

/// The ask this message closes, when that ask was created in the window and the close counts by the same rule as on
/// the board: a `review:` ask only from a member other than the asker, every other class only from the asker (#2043).
fn closed_ask(w: &AskWord, created: &Created) -> Option<AskKey> {
    let key = earlier_ask(w, closed_target(&w.text)?)?;
    let (asker, _, ask_text) = created.get(&key)?;
    close_counts(asker, ask_text, &w.sender).then_some(key)
}

/// The ask this message reopens, when that ask was created in the window and the reopen is the asker's own: only the
/// asker's `reopen #N:` counts, as on the board (#2048).
fn reopened_ask(w: &AskWord, created: &Created) -> Option<AskKey> {
    let key = earlier_ask(w, reopen_target(&w.text)?)?;
    let (asker, _, _) = created.get(&key)?;
    (w.sender == *asker).then_some(key)
}

/// What became of the created asks: seconds to the first answer, those closed and not reopened since, how many of
/// those closes say `unresolved`, and how many asks their asker reopened.
struct Outcomes {
    first: HashMap<AskKey, i64>,
    closed: i64,
    unresolved: i64,
    reopened: i64,
    /// Who answered which ask.
    answered: HashSet<(String, AskKey)>,
}

/// Counts by name, most first, then by name.
fn by_member<'a>(names: impl Iterator<Item = &'a String>) -> Counts {
    let mut n: BTreeMap<String, i64> = BTreeMap::new();
    for name in names {
        *n.entry(name.clone()).or_default() += 1;
    }
    let mut counts: Counts = n.into_iter().collect();
    counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    counts
}

/// Created asks klatch routed to a member other than the asker, once for each member, and those of them that member
/// answered. Routes older than their keep time are pruned, so an old window counts fewer.
fn routed_to_members(
    conn: &Connection,
    o: &StatsOptions,
    created: &Created,
    answered: &HashSet<(String, AskKey)>,
) -> Result<(i64, i64)> {
    if !has(conn, "ask_routes")? {
        return Ok((0, 0));
    }
    let routes: Vec<(String, i64, String)> = rows(
        conn,
        "SELECT DISTINCT room,seq,member FROM ask_routes WHERE (?1 IS NULL OR room=?1)",
        o,
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (mut made, mut done) = (0, 0);
    for (room, seq, member) in routes {
        let key = (room, seq);
        if created
            .get(&key)
            .is_some_and(|(asker, _, _)| *asker != member)
        {
            made += 1;
            done += i64::from(answered.contains(&(member, key)));
        }
    }
    Ok((made, done))
}

fn answers_and_closes(words: &[AskWord], sealed: &HashSet<String>, created: &Created) -> Outcomes {
    let mut first: HashMap<AskKey, i64> = HashMap::new();
    let mut latest_close: HashMap<AskKey, (i64, bool)> = HashMap::new();
    let mut latest_reopen: HashMap<AskKey, i64> = HashMap::new();
    let mut answered = HashSet::new();
    for w in words.iter().filter(|w| !sealed.contains(&w.label)) {
        if let Some((key, secs)) = answer_delay(w, created) {
            answered.insert((w.sender.clone(), key.clone()));
            let e = first.entry(key).or_insert(i64::MAX);
            *e = (*e).min(secs);
        }
        if let Some(key) = closed_ask(w, created) {
            // words come in seq order, so the last one written is the standing close
            let unresolved = close_outcome(&w.text) == Some(CloseOutcome::Unresolved);
            latest_close.insert(key, (w.seq, unresolved));
        }
        if let Some(key) = reopened_ask(w, created) {
            let e = latest_reopen.entry(key).or_insert(w.seq);
            *e = (*e).max(w.seq);
        }
    }
    // closed unless the asker reopened after the latest close, by the board's own rule
    let standing: Vec<bool> = latest_close
        .iter()
        .filter(|(key, (close, _))| still_ended(Some(*close), latest_reopen.get(*key).copied()))
        .map(|(_, (_, unresolved))| *unresolved)
        .collect();
    Outcomes {
        first,
        closed: standing.len() as i64,
        unresolved: standing.iter().filter(|u| **u).count() as i64,
        reopened: latest_reopen.len() as i64,
        answered,
    }
}

/// How many created asks declared a scope.
fn with_scope(conn: &Connection, o: &StatsOptions, created: &Created) -> Result<i64> {
    if !has(conn, "ask_scopes")? {
        return Ok(0);
    }
    let scoped: Vec<AskKey> = rows(
        conn,
        "SELECT room,seq FROM ask_scopes WHERE (?1 IS NULL OR room=?1)",
        o,
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(scoped.iter().filter(|k| created.contains_key(*k)).count() as i64)
}

/// How many created asks carry refs, and the refs by kind.
fn with_refs(conn: &Connection, o: &StatsOptions, created: &Created) -> Result<(i64, Counts)> {
    if !has(conn, "ask_refs")? {
        return Ok((0, Vec::new()));
    }
    let refs: Vec<(String, i64, String)> = rows(
        conn,
        "SELECT room,seq,kind FROM ask_refs WHERE (?1 IS NULL OR room=?1)",
        o,
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let mut with: HashSet<AskKey> = HashSet::new();
    let mut kinds: BTreeMap<String, i64> = BTreeMap::new();
    for (room, seq, kind) in refs {
        if created.contains_key(&(room.clone(), seq)) {
            with.insert((room, seq));
            *kinds.entry(vocab(&kind)).or_default() += 1;
        }
    }
    Ok((with.len() as i64, kinds.into_iter().collect()))
}

/// The critical path of one room's asks and answers in the window (#3061); a report over every room has none.
pub(super) fn handoffs(
    conn: &Connection,
    o: &StatsOptions,
    sealed: &HashSet<String>,
) -> Result<Option<HandoffChain>> {
    if o.room.is_none() {
        return Ok(None);
    }
    let since = o.since.unwrap_or(0);
    let words = ask_words(conn, o)?;
    let open: Vec<HandoffWord> = words
        .iter()
        .filter(|w| !sealed.contains(&w.label) && w.ts >= since)
        .map(|w| HandoffWord {
            seq: w.seq,
            sender: &w.sender,
            ts: w.ts,
            head: &w.text,
        })
        .collect();
    Ok(handoff_chain(&open))
}

/// The asks, their answers and closes, from the first characters of ask-word messages outside sealed labels.
pub(super) fn asks(
    conn: &Connection,
    o: &StatsOptions,
    sealed: &HashSet<String>,
) -> Result<AskCounts> {
    let sealed_unread = one(
        conn,
        &format!(
            "SELECT COUNT(*) FROM messages WHERE {LIVE} AND label IN (SELECT substr(key,8) FROM policy WHERE key LIKE 'sealed:%')"
        ),
        o,
    )?;
    let words = ask_words(conn, o)?;
    let created = created_asks(&words, sealed, o.since.unwrap_or(0));
    let done = answers_and_closes(&words, sealed, &created);
    let (first_answer_median, first_answer_p90) =
        median_and_p90(done.first.values().copied().collect());
    let (with_refs, ref_kinds) = with_refs(conn, o, &created)?;
    let (routed, routed_answered) = routed_to_members(conn, o, &created, &done.answered)?;
    Ok(AskCounts {
        routed,
        routed_answered,
        sealed_unread,
        created: created.len() as i64,
        answered: done.first.len() as i64,
        closed: done.closed,
        reopened: done.reopened,
        unresolved: done.unresolved,
        first_answer_median,
        first_answer_p90,
        with_scope: with_scope(conn, o, &created)?,
        with_refs,
        ref_kinds,
        opened_by: by_member(created.values().map(|(asker, _, _)| asker)),
        answered_by: by_member(done.answered.iter().map(|(who, _)| who)),
    })
}

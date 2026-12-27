//! Which messages belong to an ended ask (#2973): the stored state that lets the open asks of a room be read without
//! its history of closed ones. It only ever leaves words out, so a missing row costs time and never an ask, and it is
//! written from unsealed words alone: what a reader without a key cannot see never ends an ask for that reader.

use super::{be, schema::WORD_HEAD};
use crate::domain::{ASK_WORDS, Result, ended_at, is_ask, word_target};
use crate::keys::TEXT_PREFIX;
use rusqlite::{Connection, OptionalExtension, params};

/// Work out again whether ask `n` of `room` has ended, and keep its words apart if so. To be called in the
/// transaction that added a word naming it.
pub(super) fn resettle(conn: &Connection, room: &str, n: i64) -> Result<()> {
    conn.prepare_cached("DELETE FROM settled_words WHERE room=?1 AND ask=?2")
        .and_then(|mut st| st.execute(params![room, n]))
        .map_err(be)?;
    let ask: Option<(String, String)> = conn
        .prepare_cached(
            "SELECT COALESCE(sender,''), COALESCE(body,'') FROM messages WHERE room=?1 AND seq=?2",
        )
        .and_then(|mut st| {
            st.query_row(params![room, n], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })
        .map_err(be)?;
    let Some((asker, text)) = ask.filter(|(_, text)| is_ask(text)) else {
        return Ok(());
    };
    let heads = heads();
    // a sealed body is ciphertext here, so it names no number and is never among the words
    let after: Vec<(i64, String, String)> = conn
        .prepare_cached(&format!(
            "SELECT seq, COALESCE(sender,''), body FROM messages WHERE room=?1 AND seq>?2 AND substr(body,1,{WORD_HEAD}) IN ({heads})"
        ))
        .and_then(|mut st| {
            st.query_map(params![room, n], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })
        .map_err(be)?;
    let words: Vec<_> = after
        .iter()
        .filter(|(_, _, body)| word_target(body) == Some(n))
        .collect();
    let said = words
        .iter()
        .map(|(seq, sender, body)| (*seq, sender.as_str(), body.as_str()));
    let Some(end) = ended_at(n, (&asker, &text), said) else {
        return Ok(());
    };
    // a sealed message of the asker after the end may be a reopen, which only a key holder can read
    let may_be_reopened: bool = conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE room=?1 AND seq>?2 AND sender=?3 AND substr(body,1,?4)=?5)",
        )
        .and_then(|mut st| {
            let mark = (TEXT_PREFIX.len() as i64, TEXT_PREFIX);
            st.query_row(params![room, end, asker, mark.0, mark.1], |r| r.get(0))
        })
        .map_err(be)?;
    if may_be_reopened {
        return Ok(());
    }
    let mut keep = conn
        .prepare_cached("INSERT OR REPLACE INTO settled_words(room,seq,ask) VALUES(?1,?2,?3)")
        .map_err(be)?;
    for seq in std::iter::once(n).chain(words.iter().map(|w| w.0)) {
        keep.execute(params![room, seq, n]).map_err(be)?;
    }
    Ok(())
}

/// After a message with the plain text `body` was added to `room`.
pub(super) fn added(conn: &Connection, room: &str, body: &str) -> Result<()> {
    match word_target(body) {
        Some(n) => resettle(conn, room, n),
        None => Ok(()),
    }
}

/// Work out every ask again: for a store that had none of this state, and after stored text was sealed.
pub(super) fn rebuild(conn: &Connection) -> Result<()> {
    conn.execute_batch("DELETE FROM settled_words;")
        .map_err(be)?;
    let heads = heads();
    let bodies: Vec<(String, String)> = conn
        .prepare(&format!(
            "SELECT room, body FROM messages WHERE substr(body,1,{WORD_HEAD}) IN ({heads})"
        ))
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .map_err(be)?;
    let named: std::collections::BTreeSet<(String, i64)> = bodies
        .into_iter()
        .filter_map(|(room, body)| Some((room, word_target(&body)?)))
        .collect();
    for (room, n) in named {
        resettle(conn, &room, n)?;
    }
    Ok(())
}

/// The leading characters of the words of an ask, as a list for `IN`. They are this program's own constants.
fn heads() -> String {
    let mut heads: Vec<String> = ASK_WORDS
        .iter()
        .map(|w| format!("'{}'", w.chars().take(WORD_HEAD).collect::<String>()))
        .collect();
    heads.sort_unstable();
    heads.dedup();
    heads.join(",")
}

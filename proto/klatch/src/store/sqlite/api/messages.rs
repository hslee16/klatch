//! The SQLite side of the `MessageStore` area.

use super::super::messaging::View;
use super::super::schema::{POSTS_SINCE_SQL, WORD_HEAD};
use super::super::{MESSAGE_COLUMNS, SqliteStore, be};
use crate::domain::{ASK_WORDS, Message, Posted, QUESTION_PREFIX, QUESTION_WORDS, Result};
use crate::keys::TEXT_PREFIX;
use crate::store::{MessageStore, Shown};
use crate::store::{NewMessage, Seat, Seq};
use rusqlite::params;

impl SqliteStore {
    /// The statement and parameters `words` runs for `room`: the rows whose stored body starts with a prefix, plus every
    /// row of a label in `held`.
    pub(in crate::store::sqlite) fn words_sql<'a>(
        &self,
        room: &'a str,
        prefixes: &[&'a str],
        held: &'a [String],
    ) -> (String, Vec<&'a str>) {
        // substr compares exactly (LIKE ignores case and reads % and _ as wildcards)
        let tests = (0..prefixes.len())
            .map(|i| format!("substr(body,1,{})=?{}", prefixes[i].chars().count(), i + 2))
            .collect::<Vec<_>>()
            .join(" OR ");
        // A sealed body is ciphertext on disk, so the SQL match cannot see a word in it (#2124). The rows of the labels
        // this principal holds a key for are read as well and matched after opening; a reader without the key gets no
        // row of that label, so nothing about a sealed message reaches it and the scan costs nothing for it.
        let first_label = prefixes.len() + 2;
        let sealed = if held.is_empty() {
            String::new()
        } else {
            let marks = (0..held.len())
                .map(|i| format!("?{}", first_label + i))
                .collect::<Vec<_>>()
                .join(",");
            format!(" OR label IN ({marks})")
        };
        let mut args: Vec<&str> = vec![room];
        args.extend(prefixes);
        args.extend(held.iter().map(String::as_str));
        // The rows to test are those the index on the leading characters names: the heads of the words and, for a
        // key holder, of a sealed body. A word shorter than the head cannot use it and reads the whole room.
        let head = if prefixes.iter().all(|p| p.chars().count() >= WORD_HEAD) {
            let sealed_mark = (!held.is_empty()).then_some(TEXT_PREFIX);
            let mut heads: Vec<&str> = prefixes
                .iter()
                .copied()
                .chain(sealed_mark)
                .map(|p| {
                    let end = p.char_indices().nth(WORD_HEAD).map_or(p.len(), |(i, _)| i);
                    &p[..end]
                })
                .collect();
            heads.sort_unstable();
            heads.dedup();
            let first = args.len() + 1;
            let marks = (0..heads.len())
                .map(|i| format!("?{}", first + i))
                .collect::<Vec<_>>()
                .join(",");
            args.extend(heads);
            format!(" AND substr(body,1,{WORD_HEAD}) IN ({marks})")
        } else {
            String::new()
        };
        // `+seq`: otherwise the planner reads the whole room through `messages_room_seq` to skip the sort
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages WHERE room=?1{head} AND ({tests}{sealed}) ORDER BY +seq"
        );
        (sql, args)
    }
}

impl SqliteStore {
    /// `words` for the ask words, without those of an ended ask (#2973).
    pub(in crate::store::sqlite) fn open_words_sql<'a>(
        &self,
        room: &'a str,
        held: &'a [String],
    ) -> (String, Vec<&'a str>) {
        let (sql, args) = self.words_sql(room, &ASK_WORDS, held);
        let sql = sql.replace(
            " ORDER BY +seq",
            " AND NOT EXISTS(SELECT 1 FROM settled_words s WHERE s.room=messages.room AND s.seq=messages.seq) ORDER BY +seq",
        );
        (sql, args)
    }

    /// `words` for the question words, without those of an ended ask (#2973). An ask that may have promoted a
    /// question is read even when it ended.
    fn question_words_sql<'a>(&self, room: &'a str, held: &'a [String]) -> (String, Vec<&'a str>) {
        let (sql, args) = self.words_sql(room, &QUESTION_WORDS, held);
        let sql = sql.replace(
            " ORDER BY +seq",
            " AND (instr(body,'(from question #')>0 OR NOT EXISTS(SELECT 1 FROM settled_words s WHERE s.room=messages.room AND s.seq=messages.seq)) ORDER BY +seq",
        );
        (sql, args)
    }

    fn matching(
        &self,
        (sql, args): (String, Vec<&str>),
        prefixes: &[&str],
    ) -> Result<Vec<Message>> {
        let found = self.rows(&sql, rusqlite::params_from_iter(args), |r| {
            self.open_word(r)
        })?;
        Ok(found
            .into_iter()
            .flatten()
            .filter(|m| prefixes.iter().any(|p| m.body.starts_with(p)))
            .collect())
    }
}

impl MessageStore for SqliteStore {
    fn join(&self, room: &str, member: &str, now: i64) -> Result<()> {
        self.touch(room, member, now)?;
        // joining a working room again is coming back to it (#2973)
        self.do_drop_ask_exit(room, member)
    }

    fn seat(&self, at: Seat, now: i64) -> Result<()> {
        self.write(
            "INSERT INTO members(room,name,joined,last_seen,muted) VALUES(?1,?2,?3,0,?4)
                 ON CONFLICT(room,name) DO NOTHING",
            params![
                at.room,
                at.member,
                now,
                super::super::exec::starts_muted(at.room)
            ],
        )
    }

    fn post_as(&self, message: &NewMessage, now: i64) -> Result<Posted> {
        self.do_post_as(message, now)
    }

    fn read(&self, at: Seat, advance: bool, now: i64) -> Result<Vec<Message>> {
        self.do_read(at, advance, now)
    }

    fn look(&self, at: Seat, _now: i64) -> Result<Vec<Message>> {
        Ok(self.unread_after(at.room, at.member)?.0)
    }

    fn wait_poll(&self, at: Seat, now: i64) -> Result<Vec<Message>> {
        self.do_wait_poll(at.room, at.member, now)
    }

    fn wait_seen(&self, at: Seat, seq: Seq, now: i64) -> Result<()> {
        self.update_member(
            (at.room, at.member, now),
            "UPDATE members SET wait_seq=MAX(wait_seq,?3) WHERE room=?1 AND name=?2",
            &seq.0,
        )
    }

    fn wake_poll(&self, at: Seat, now: i64) -> Result<Vec<Message>> {
        self.do_wake_poll(at.room, at.member, now)
    }

    fn wake_seen(&self, at: Seat, seq: Seq, now: i64) -> Result<bool> {
        self.immediate(|| {
            self.touch(at.room, at.member, now)?;
            let moved = self.exec(
                "UPDATE members SET wake_seq=?3 WHERE room=?1 AND name=?2 AND wake_seq<?3",
                params![at.room, at.member, seq.0],
            )?;
            Ok(moved > 0)
        })
    }

    fn hook_read(&self, at: Seat, now: i64) -> Result<Vec<Message>> {
        self.do_hook_read(at.room, at.member, now)
    }

    fn change_token(&self) -> Option<u64> {
        // SQLite's own change counter for this connection: it differs after any other connection commits. A failure
        // is "no token", so the waiter falls back to its timer.
        self.conn
            .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .ok()
            .and_then(|v| u64::try_from(v).ok())
    }

    fn posts_since(&self, member: &str, since: i64) -> Result<Vec<i64>> {
        self.rows(POSTS_SINCE_SQL, params![member, since], |r| r.get(0))
    }

    fn tail(&self, room: &str, after_seq: i64, limit: usize) -> Result<Vec<Message>> {
        self.rows(&format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages WHERE room=?1 AND seq>?2 ORDER BY seq LIMIT ?3"
            ), params![room, after_seq, limit as i64], |r| self.open_message(r))
    }

    fn words(&self, room: &str, prefixes: &[&str]) -> Result<Vec<Message>> {
        if prefixes.is_empty() {
            return Ok(Vec::new());
        }
        let held = self.held_labels();
        self.matching(self.words_sql(room, prefixes, &held), prefixes)
    }

    fn open_ask_words(&self, room: &str) -> Result<Vec<Message>> {
        let held = self.held_labels();
        self.matching(self.open_words_sql(room, &held), &ASK_WORDS)
    }

    fn question_words(&self, room: &str) -> Result<Vec<Message>> {
        // most rooms have no question: their asks and answers are then not read at all (#2973)
        if self.words(room, &[QUESTION_PREFIX])?.is_empty() {
            return Ok(Vec::new());
        }
        let held = self.held_labels();
        self.matching(self.question_words_sql(room, &held), &QUESTION_WORDS)
    }

    fn message_room(&self, id: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row("SELECT room FROM messages WHERE mid=?1", params![id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(be)
    }

    fn head(&self, room: &str) -> Result<i64> {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(seq),0) FROM messages WHERE room=?1",
                params![room],
                |r| r.get(0),
            )
            .map_err(be)
    }

    fn mark_shown(&self, at: Seat, channel: Shown, seqs: &[Seq], now: i64) -> Result<()> {
        self.do_mark_shown(at, View { channel, seqs }, now)
    }

    fn advance_cursor(&self, at: Seat, seq: Seq, now: i64) -> Result<()> {
        let Seat { room, member } = at;
        // One statement, so it is atomic: forward only, and clamped to the room's head so an
        // acknowledgement can never skip a message that has not arrived yet.
        self.exec(
                "INSERT INTO members(room,name,joined,last_seen,last_seq,muted)
                 VALUES(?1,?2,?4,?4,MAX(0,MIN(?3,(SELECT COALESCE(MAX(seq),0) FROM messages WHERE room=?1))),?5)
                 ON CONFLICT(room,name) DO UPDATE SET
                   last_seq=MAX(last_seq,MIN(?3,(SELECT COALESCE(MAX(seq),0) FROM messages WHERE room=?1))),
                   last_seen=?4",
                params![room, member, seq.0, now, super::super::exec::starts_muted(room)],
            )?;
        Ok(())
    }
}

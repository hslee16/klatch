//! The JSON a coding agent puts on a hook's standard input, and what klatch does when it cannot read it (#2384): it
//! says which of three things happened, and keeps the few top-level ids that did arrive, so a hook is never guessed
//! to belong to another session.

use crate::sync::Mutex;
use serde_json::{Map, Value};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

/// The most of a hook's input that is read, and the longest the read may take.
const MAX_BYTES: usize = 1 << 20;
const READ_LIMIT: Duration = Duration::from_millis(1500);

/// The top-level fields kept from an input that cannot be read whole: who the hook is for, whether a subagent made the
/// call, and where it works. Nothing of a tool call is kept, so no part of one is ever judged.
const KEPT: [&str; 3] = ["session_id", "agent_id", "cwd"];

/// Why a hook's input could not be read. The text is fixed: none of the input is ever in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    TooLarge,
    Late,
    NotJson,
}

impl Unreadable {
    pub fn why(self) -> &'static str {
        match self {
            Unreadable::TooLarge => "the hook input is over 1 MiB",
            Unreadable::Late => "the hook input did not arrive within 1.5 s",
            Unreadable::NotJson => "the hook input is not valid JSON",
        }
    }
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}, so klatch will not guess which session this is",
            self.why()
        )
    }
}

impl std::error::Error for Unreadable {}

/// What was on standard input. Both fields empty: there was no input.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct HookInput {
    /// The whole input, or for an unreadable one only the kept fields that arrived.
    pub value: Option<Value>,
    pub unreadable: Option<Unreadable>,
}

/// The hook input of this process. Reads nothing when standard input is a terminal.
pub(crate) fn stdin_input() -> HookInput {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return HookInput::default();
    }
    read_input(std::io::stdin(), READ_LIMIT)
}

/// Claude Code writes the JSON at once and closes the pipe. Anything else (a script that holds standard input open, a
/// pipe nobody writes to) must not make a hook wait for ever, so the read is time-bounded. What has arrived is kept
/// outside the reading thread, so a late input still says whom it was for.
fn read_input(from: impl Read + Send + 'static, limit: Duration) -> HookInput {
    let arrived = Arc::new(Mutex::new(Vec::new()));
    let into = arrived.clone();
    let ended = crate::sync::within(limit, move || collect(from, &into)).is_some();
    let bytes = arrived
        .lock()
        .map(|mut b| std::mem::take(&mut *b))
        .unwrap_or_default();
    judge(&bytes, ended)
}

/// Read to the end, or to one byte past the cap.
fn collect(from: impl Read, into: &Mutex<Vec<u8>>) {
    let mut from = from.take(MAX_BYTES as u64 + 1);
    let mut chunk = [0u8; 8192];
    loop {
        let n = match from.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let Ok(mut all) = into.lock() else { return };
        all.extend_from_slice(&chunk[..n]);
    }
}

/// What the bytes are; `ended` says whether the input was read to its end (or past the cap) in time.
fn judge(bytes: &[u8], ended: bool) -> HookInput {
    let why = if bytes.len() > MAX_BYTES {
        Unreadable::TooLarge
    } else if !ended {
        Unreadable::Late
    } else if bytes.iter().all(u8::is_ascii_whitespace) {
        return HookInput::default();
    } else {
        match serde_json::from_slice(bytes) {
            Ok(value) => {
                return HookInput {
                    value: Some(value),
                    unreadable: None,
                };
            }
            Err(_) => Unreadable::NotJson,
        }
    };
    HookInput {
        value: kept_fields(bytes),
        unreadable: Some(why),
    }
}

/// The kept fields that are whole text at the top level of a JSON object that may be cut anywhere. A parser reads it,
/// so a key written inside a tool call's input is never taken for the hook's own.
fn kept_fields(bytes: &[u8]) -> Option<Value> {
    use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

    struct Kept<'a>(&'a mut Map<String, Value>);

    impl<'de> Visitor<'de> for Kept<'_> {
        type Value = ();

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while let Some(key) = map.next_key::<String>()? {
                if !KEPT.contains(&key.as_str()) {
                    map.next_value::<IgnoredAny>()?;
                } else if let Value::String(text) = map.next_value()? {
                    self.0.insert(key, Value::String(text));
                }
            }
            Ok(())
        }
    }

    let mut found = Map::new();
    // the error of a cut input is expected: what came before it is already in `found`
    let _ = serde_json::Deserializer::from_slice(bytes).deserialize_map(Kept(&mut found));
    (!found.is_empty()).then_some(Value::Object(found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cut(text: &str) -> Option<Value> {
        kept_fields(text.as_bytes())
    }

    #[test]
    fn the_ids_before_the_cut_are_kept_and_nothing_else() {
        let text = r#"{"session_id":"s-1","agent_id":"a-1","cwd":"/w","tool_name":"Write","tool_input":{"content":"xx"#;
        assert_eq!(
            cut(text),
            Some(json!({"session_id": "s-1", "agent_id": "a-1", "cwd": "/w"}))
        );
    }

    #[test]
    fn a_session_id_inside_a_tool_call_or_its_text_is_never_the_hooks_own() {
        assert_eq!(cut(r#"{"tool_input":{"session_id":"other""#), None);
        assert_eq!(cut(r#"{"tool_input":{"session_id":"other"},"x":"#), None);
        assert_eq!(
            cut(r#"{"tool_response":"\",\"session_id\":\"other\""#),
            None
        );
        assert_eq!(cut(r#"[{"session_id":"other"}"#), None);
    }

    #[test]
    fn a_cut_or_non_text_value_is_not_kept() {
        assert_eq!(cut(r#"{"session_id":"half"#), None);
        assert_eq!(cut(r#"{"session_id":7,"#), None);
        assert_eq!(cut(""), None);
    }

    #[test]
    fn a_cut_in_the_middle_of_a_character_keeps_what_came_before() {
        let mut bytes = br#"{"session_id":"s-1","c":""#.to_vec();
        bytes.extend_from_slice(&"é".as_bytes()[..1]);
        assert_eq!(kept_fields(&bytes), Some(json!({"session_id": "s-1"})));
    }

    #[test]
    fn exactly_the_cap_is_read_and_one_byte_more_is_too_large() {
        let mut text = br#"{"session_id":"s-1"}"#.to_vec();
        text.resize(MAX_BYTES, b' ');
        let whole = read_input(std::io::Cursor::new(text.clone()), READ_LIMIT);
        assert_eq!(whole.unreadable, None);
        text.push(b' ');
        let over = read_input(std::io::Cursor::new(text), READ_LIMIT);
        assert_eq!(over.unreadable, Some(Unreadable::TooLarge));
        assert_eq!(over.value, Some(json!({"session_id": "s-1"})));
    }

    #[test]
    fn an_input_that_does_not_end_in_time_is_late_and_keeps_what_arrived() {
        /// Gives its text once and then never returns.
        struct Stalls(Option<&'static [u8]>);
        impl Read for Stalls {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some(text) = self.0.take() else {
                    loop {
                        std::thread::park();
                    }
                };
                buf[..text.len()].copy_from_slice(text);
                Ok(text.len())
            }
        }
        let late = read_input(
            Stalls(Some(br#"{"session_id":"s-1","#)),
            Duration::from_millis(200),
        );
        assert_eq!(late.unreadable, Some(Unreadable::Late));
        assert_eq!(late.value, Some(json!({"session_id": "s-1"})));
    }

    #[test]
    fn nothing_or_blank_is_no_input_and_rubbish_is_not_json() {
        assert_eq!(judge(b"", true), HookInput::default());
        assert_eq!(judge(b" \n", true), HookInput::default());
        assert_eq!(judge(b"{", true).unreadable, Some(Unreadable::NotJson));
        assert_eq!(judge(b"", false).unreadable, Some(Unreadable::Late));
    }
}

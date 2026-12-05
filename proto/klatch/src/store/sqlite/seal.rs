//! Sealed message text: what binds a sealed body to its message, and how it is stored and opened.

use super::SqliteStore;
use super::rows::message_from_row;
use crate::domain::{Error, Message, Result};
use crate::store::PolicyStore;

/// The text a read yields in place of a sealed text when the reader holds no key for `label`. One producer, so an
/// importer can recognise exactly this text and refuse it (#1580).
pub(super) fn sealed_note(label: &str) -> String {
    format!("[sealed: this {label} message needs the {label} key, which you do not hold]")
}

impl SqliteStore {
    /// What binds a sealed body to its message: moved to another message or label it no longer opens.
    pub(super) fn sealed_context(id: &str, label: &str, field: &str) -> String {
        format!("klatch message {id} under {label} field {field}")
    }

    /// The body to store: sealed under the label's key when the label is sealed. A sealed label without a key is
    /// refused (plain text must never be stored under it), and so is a plain body that looks like a sealed one.
    pub(super) fn seal_text(
        &self,
        (label, id, field): (&str, &str, &str),
        body: &str,
    ) -> Result<String> {
        let sealed = self.policy_get(&format!("sealed:{label}"))?.is_some();
        if !sealed {
            if crate::keys::is_sealed_text(body) {
                return Err(Error::Invalid(
                    "a message cannot start with klatch-sealed:1:, which is how sealed text is written".into(),
                ));
            }
            return Ok(body.to_string());
        }
        let ring = self.labels.borrow();
        let Some(key) = ring.get(label) else {
            return Err(Error::Refused {
                rule: "label-key".into(),
                reason: format!("label {label} is sealed and you hold no key for it"),
            });
        };
        crate::keys::protect_text(key, Self::sealed_context(id, label, field).as_bytes(), body)
            .map_err(|e| Error::Backend(format!("no random source: {e}")))
    }

    /// A stored text, opened if it is sealed and this principal holds the label's key, and replaced by a note if not.
    pub(super) fn open_text(&self, (id, label, field): (&str, &str, &str), text: String) -> String {
        if !crate::keys::is_sealed_text(&text) {
            return text;
        }
        self.reveal_text((id, label, field), &text)
            .unwrap_or_else(|| sealed_note(label))
    }

    /// A sealed text opened, or `None` when this principal holds no key for the label or the key does not open it.
    fn reveal_text(&self, (id, label, field): (&str, &str, &str), text: &str) -> Option<String> {
        let ctx = Self::sealed_context(id, label, field);
        self.labels
            .borrow()
            .get(label)
            .and_then(|k| crate::keys::reveal_text(k, ctx.as_bytes(), text).ok())
    }

    /// The labels this principal holds a key for.
    pub(super) fn held_labels(&self) -> Vec<String> {
        self.labels
            .borrow()
            .labels()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// A message row for a prefix match (#2124): like `open_message`, but a sealed body that this principal cannot
    /// open is `None`, never the note that stands in for it, so no prefix, not even one of the note's own text, can
    /// match what the reader cannot read.
    pub(super) fn open_word(&self, r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Message>> {
        let mut m = message_from_row(r)?;
        if crate::keys::is_sealed_text(&m.body) {
            let Some(body) = self.reveal_text((&m.id, &m.label, "body"), &m.body) else {
                return Ok(None);
            };
            m.body = body;
        }
        m.payload = m
            .payload
            .map(|p| self.open_text((&m.id, &m.label, "payload"), p));
        Ok(Some(m))
    }

    /// A message row, with a sealed body opened if this principal holds the label's key and replaced by a note if not.
    pub(super) fn open_message(&self, r: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
        let mut m = message_from_row(r)?;
        m.body = self.open_text((&m.id, &m.label, "body"), m.body);
        m.payload = m
            .payload
            .map(|p| self.open_text((&m.id, &m.label, "payload"), p));
        Ok(m)
    }
}

//! A member's kind (DESIGN section 32 item 103, #301). A kind is display only and grants nothing. Where it comes
//! from: a member with a session record is a `session` (klatch knows it; no declaration changes that); any other
//! member shows what it declared, if it declared a kind that a member may declare. The declaration is the policy
//! entry `kind:NAME`, written only for the caller's own name, so no member can set another's.

use super::*;
use crate::domain::{KIND_KEY, MemberKind};
use std::collections::HashMap;

impl<S: Store> Gateway<S> {
    /// Declare the caller's own kind, or with `None` withdraw it. `session` is refused: it is derived from a session
    /// record, not claimed.
    pub fn set_kind(&self, who: &Principal, kind: Option<MemberKind>) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        self.refuse_facilitator(who, "kind")?;
        if kind.is_some_and(|k| !k.declarable()) {
            return Err(Error::Invalid(
                "a member cannot declare its kind as session: klatch derives that from the session record; \
                 declare bot, service or human"
                    .into(),
            ));
        }
        self.store.policy_set(
            &format!("{KIND_KEY}{}", who.member),
            kind.map(MemberKind::word),
            self.now(),
        )
    }

    /// The caller's kind as others see it: `session` when it has a session record, else its declaration.
    pub fn kind_of(&self, who: &Principal) -> Result<Option<MemberKind>> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        if self.store.session_of_member(&who.member)?.is_some() {
            return Ok(Some(MemberKind::Session));
        }
        Ok(self
            .store
            .policy_get(&format!("{KIND_KEY}{}", who.member))?
            .as_deref()
            .and_then(declared))
    }

    /// Fill in where each member listed was observed (#181): the repository id and the short directory name, from
    /// the host's observations. Display only; the full directory path is dropped here and never leaves the store
    /// through `who` or the board.
    pub(super) fn with_places(&self, members: &mut [MemberInfo]) -> Result<()> {
        for m in members {
            let scope = self.store.member_scope(&m.name)?;
            m.place = self.store.member_attrs(&m.name)?.and_then(|a| {
                let repository = (!a.repository.is_empty()).then_some(a.repository);
                // #894: a declared scope naming a repository that is not the derived one. A scope that names no
                // repository (a role, a bot's area) never differs.
                let scope_differs = match (&scope, &repository) {
                    (Some(s), Some(r)) => s.starts_with("git:") && s != r,
                    _ => false,
                };
                let place = crate::domain::MemberPlace {
                    repository,
                    directory: crate::domain::short_dir_name(&a.directory),
                    scope_differs,
                };
                (place.repository.is_some() || place.directory.is_some()).then_some(place)
            });
        }
        Ok(())
    }

    /// Fill in the permission mode each member last reported (#677), for display and for choosing a wake path. One
    /// read of the recorded modes for all of them; a member whose hooks never ran keeps `None`.
    pub(super) fn with_modes(&self, members: &mut [MemberInfo]) -> Result<()> {
        let modes: HashMap<String, String> = self
            .store
            .member_modes()?
            .into_iter()
            .map(|(member, mode, _)| (member, mode))
            .collect();
        for m in members {
            m.mode = modes.get(&m.name).cloned();
        }
        Ok(())
    }

    /// Mark each member that was admitted in flag mode of the room's requirement and has not since been admitted
    /// cleanly (#878). Display only: a mark is a note that the member's harness lacks a capability, not authority.
    pub(super) fn with_advisory(&self, room: &str, members: &mut [MemberInfo]) -> Result<()> {
        let prefix = super::room_require::advisory_prefix(room);
        let flagged = self.store.policy_list(&prefix)?;
        for m in members {
            m.advisory = flagged
                .iter()
                .any(|(key, _)| key.strip_prefix(&prefix) == Some(m.name.as_str()));
        }
        Ok(())
    }

    /// Fill in how much identity evidence klatch holds for each member listed (#1410): a live credential a human
    /// issued (`credentialed`), else a session record (`evidenced`), else none (`unverified`). Both are read from what
    /// the store already keeps, nothing is collected here, and the result is for display only: nothing in the
    /// gateway, the admin acts or the launcher reads the level.
    pub(super) fn with_evidence(&self, members: &mut [MemberInfo]) -> Result<()> {
        for m in members {
            let ended = m.status.as_deref() == Some(crate::domain::SESSION_END_STATUS);
            m.evidence = self.evidence_of(&m.name)?.unless_ended(ended);
        }
        Ok(())
    }

    /// Fill in the harness each member listed runs in (#1561 item 2), computed now from the registry record of the
    /// member's session: no column, nothing stored. A member with no session, no record, or a record the source does
    /// not believe shows `None`. The word is fixed per registry (never a record's text) and is for display only:
    /// nothing in the gateway, the admin acts or the launcher reads it, and it is no authorization input.
    pub(super) fn with_harness_shown(&self, members: &mut [MemberInfo]) -> Result<()> {
        let Some(source) = &self.harness_records else {
            return Ok(());
        };
        for m in members {
            m.harness_shown = match self.store.session_of_member(&m.name)? {
                Some(session) => source.harness_of(&session).map(String::from),
                None => None,
            };
        }
        Ok(())
    }

    /// Fill in the harness a launcher declared for each member listed (#880), read from the policy row written with
    /// the member's credential. Believed only while that credential is live, and only as a word of the closed
    /// `DeclaredHarness` vocabulary (anything else shows nothing), so a forged row or a hostile value never reaches a
    /// display. The launcher's word, not evidence; display only: nothing in the gateway, the admin acts or the
    /// launcher reads it, and it is no authorization input.
    pub(super) fn with_declared_harness(&self, members: &mut [MemberInfo]) -> Result<()> {
        for m in members {
            m.declared_harness = self.declared_harness_of(&m.name)?;
        }
        Ok(())
    }

    fn declared_harness_of(&self, name: &str) -> Result<Option<String>> {
        let live = self
            .store
            .credential(name)?
            .is_some_and(|c| !c.revoked && self.now() < c.expires);
        if !live {
            return Ok(None);
        }
        let row = self.store.policy_get(&format!(
            "{}{name}",
            super::workers::DECLARED_HARNESS_PREFIX
        ))?;
        Ok(row
            .as_deref()
            .and_then(crate::domain::DeclaredHarness::parse)
            .map(|h| h.word().to_string()))
    }

    /// The evidence level of one member, from what the store already keeps.
    fn evidence_of(&self, name: &str) -> Result<crate::domain::EvidenceLevel> {
        let live_credential = self
            .store
            .credential(name)?
            .is_some_and(|c| !c.revoked && self.now() < c.expires);
        Ok(if live_credential {
            crate::domain::EvidenceLevel::Credentialed
        } else if self.store.session_of_member(name)?.is_some() {
            crate::domain::EvidenceLevel::Evidenced
        } else {
            crate::domain::EvidenceLevel::Unverified
        })
    }

    /// Whether `name` holds a live credential a human issued (#2034). The one reader of the level that is not a
    /// display of the level itself: the board uses it to tell a confirmed `merged:` word from a claim. It is read when
    /// the board is built, so a credential revoked or expired later stops counting. Never an admin or launcher act:
    /// `tests/evidence_level_is_display_only.rs` lists the only files that may call it.
    pub(super) fn is_credentialed(&self, name: &str) -> Result<bool> {
        Ok(self.evidence_of(name)? == crate::domain::EvidenceLevel::Credentialed)
    }

    /// The one overlay that marks flagged senders on what a reader is returned (#990, #878): `read`, `wait` and the
    /// hook digest pass their messages through here. A message is marked when its sender holds the room's advisory
    /// policy key, so the mark comes from the gateway's record and never from the message, and a stored message is
    /// never changed. One prefix read, skipped when there is nothing to mark.
    pub(super) fn mark_advisory(
        &self,
        room: &str,
        mut messages: Vec<Message>,
    ) -> Result<Vec<Message>> {
        if messages.is_empty() {
            return Ok(messages);
        }
        let prefixed: Vec<Message> = messages
            .iter()
            .filter(|m| m.body.starts_with(crate::domain::DIRECTIVE_PREFIX))
            .cloned()
            .collect();
        let coordinators = self.coordinators_among(&prefixed);
        let prefix = super::room_require::advisory_prefix(room);
        let flagged = self.store.policy_list(&prefix)?;
        for m in &mut messages {
            m.directive = crate::domain::is_directive(m, &coordinators);
            m.advisory = flagged
                .iter()
                .any(|(key, _)| key.strip_prefix(&prefix) == Some(m.sender.as_str()));
        }
        self.mark_ask_scopes(room, &mut messages)?;
        Ok(messages)
    }

    /// The same overlay shows the scope an asker declared on an ask (#1171): an ask message (`seeking:`) gets the
    /// scope stored for its seq. The scope comes from the ask's record, never from the text, and a stored message is
    /// never changed. One read, skipped when no message is an ask.
    fn mark_ask_scopes(&self, room: &str, messages: &mut [Message]) -> Result<()> {
        let carries = |m: &Message| {
            m.body.starts_with(crate::domain::ASK_PREFIX) || crate::domain::is_question(&m.body)
        };
        if !messages.iter().any(carries) {
            return Ok(());
        }
        let seqs: Vec<i64> = messages
            .iter()
            .filter(|m| carries(m))
            .map(|m| m.seq)
            .collect();
        let scopes = self.store.ask_scopes(room, &seqs)?;
        let refs = self.store.ask_refs(room, &seqs)?;
        for m in messages {
            if carries(m) {
                m.scope = scopes
                    .iter()
                    .find(|(seq, _)| *seq == m.seq)
                    .map(|(_, scope)| scope.clone());
                // the refs of #1318 come from the same record: never from the text, and never changed by it
                m.refs = refs
                    .iter()
                    .find(|(seq, _)| *seq == m.seq)
                    .map(|(_, r)| r.clone())
                    .unwrap_or_default();
            }
        }
        Ok(())
    }

    /// Fill in the kind of each member listed: a session record first, else the member's declaration. One read of
    /// the declarations for all of them.
    pub(super) fn with_kinds(&self, members: &mut [MemberInfo]) -> Result<()> {
        let declared_by: HashMap<String, MemberKind> = self
            .store
            .policy_list(KIND_KEY)?
            .into_iter()
            .filter_map(|(key, value)| {
                let name = key.strip_prefix(KIND_KEY)?.to_string();
                Some((name, declared(&value)?))
            })
            .collect();
        for m in members {
            m.kind = if self.store.session_of_member(&m.name)?.is_some() {
                Some(MemberKind::Session)
            } else {
                declared_by.get(&m.name).copied()
            };
        }
        Ok(())
    }
}

/// A stored declaration that is in the vocabulary and is one a member may make; anything else reads as no kind.
fn declared(value: &str) -> Option<MemberKind> {
    MemberKind::parse(value).filter(|k| k.declarable())
}

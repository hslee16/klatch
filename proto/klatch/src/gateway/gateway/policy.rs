//! Labels, clearance and the record of refused calls (epic #9, DESIGN D3 and D4). The administrator sets a label on
//! a room and a clearance on a member; the gateway refuses a member below a room's label and a message labelled
//! above its room, and keeps one record for each refusal. The record names the rule and never the text.

use super::*;
use crate::domain::{LabelChain, NEXT_STEP, RefusalRecord};
use crate::store::NewRefusal;

/// Why two labels cannot both be sealed: their keys could not be told apart in the key store (#2253). The names are
/// valid label names, shown escaped all the same.
fn key_name_conflict(label: &str, other: &str) -> String {
    format!(
        "labels {} and {} cannot both have a key of their own: their key names collide (labels that differ only in \
         characters a key name folds, such as . and _, or where one is the other plus -next); rename one of them",
        shown(label),
        shown(other)
    )
}

impl<S: Store> Gateway<S> {
    /// The label order: the default four levels unless the administrator set a chain.
    pub(super) fn chain(&self) -> Result<LabelChain> {
        match self.store.policy_get("chain")? {
            Some(text) => LabelChain::parse(&text).map_err(Error::Backend),
            None => Ok(LabelChain::default()),
        }
    }

    /// The highest clearance any agent may hold.
    pub(super) fn cap(&self, chain: &LabelChain) -> Result<String> {
        Ok(self
            .store
            .policy_get("cap")?
            .unwrap_or_else(|| chain.default_cap().to_string()))
    }

    /// A room's label; the lowest level for a room nobody labelled. A direct message room's label is the lower of
    /// its two members' clearances.
    pub fn room_label(&self, room: &str) -> Result<String> {
        if let Some((a, b)) = self.dm_pair(room)? {
            let (ca, cb) = (self.clearance_of(&a)?, self.clearance_of(&b)?);
            let chain = self.chain()?;
            return Ok(chain.min(&ca, &cb).unwrap_or("unknown").to_string());
        }
        match self.store.policy_get(&format!("label:{room}"))? {
            Some(label) => Ok(label),
            None => Ok(self.chain()?.lowest().to_string()),
        }
    }

    /// A member's clearance; the lowest level for a member nobody cleared.
    pub fn clearance_of(&self, member: &str) -> Result<String> {
        match self.store.policy_get(&format!("clearance:{member}"))? {
            Some(label) => Ok(label),
            None => Ok(self.chain()?.lowest().to_string()),
        }
    }

    /// Refuse a member whose clearance is below the room's label. A label the chain does not have never
    /// qualifies, so a room or member left with a stale label fails closed.
    pub(super) fn check_clearance(&self, who: &Principal, room: &str) -> Result<()> {
        let chain = self.chain()?;
        let (label, held) = (
            self.room_label(room)?,
            self.clearance_in(&who.member, room)?,
        );
        if chain.dominates(&held, &label) {
            return Ok(());
        }
        Err(Error::Refused {
            rule: "clearance".into(),
            reason: format!(
                "room {room} is labelled {label}, above your clearance {held}; {NEXT_STEP}ask the admin to raise your clearance or to relabel the room",
                room = shown(room),
                held = shown(held),
                label = shown(label)
            ),
        })
    }

    /// The label a post goes under: the one asked for, else the room's. A post above its room's label is refused
    /// (R8): a private fact cannot enter a public room.
    pub(super) fn post_label(
        &self,
        who: &Principal,
        room: &str,
        asked: Option<&str>,
    ) -> Result<String> {
        let chain = self.chain()?;
        let room_label = self.room_label(room)?;
        let label = asked.unwrap_or(&room_label);
        known_label(&chain, label)?;
        if chain.dominates(&room_label, label) {
            return Ok(label.to_string());
        }
        let e = Error::Refused {
            rule: "label".into(),
            reason: format!(
                "a {label} message cannot go into room {room}, which is labelled {room_label}; {NEXT_STEP}post it to a room labelled {label} or higher; to release a message already posted, run `klatch cross SOURCE SEQ --to {room}`",
                room = shown(room),
                label = shown(label),
                room_label = shown(room_label)
            ),
        };
        self.note_refusal(who, (room, "post"), &e);
        Err(e)
    }

    /// Keep a record of a refusal; any other error is not one.
    pub(super) fn note_refusal(&self, who: &Principal, (room, operation): (&str, &str), e: &Error) {
        if let Error::Refused { rule, .. } = e {
            // a refused call stays refused whether or not the record could be kept
            let now = self.now();
            let _ = self
                .store
                .record_refusal(&NewRefusal::new(&who.member, room, operation, rule), now);
            let _ = self.check_breaker(who, now);
        }
    }

    /// Keep a record of a refusal unless the member already has one for the same rule within `window_secs`. The look
    /// and the write are one step in the store, so concurrent processes of one member cannot each keep a row (#1748).
    pub(super) fn note_refusal_unless_recent(
        &self,
        who: &Principal,
        (room, operation): (&str, &str),
        e: &Error,
        window_secs: i64,
    ) {
        if let Error::Refused { rule, .. } = e {
            let now = self.now();
            let entry = NewRefusal::new(&who.member, room, operation, rule);
            if let Ok(true) = self
                .store
                .record_refusal_unless_recent(&entry, now, window_secs)
            {
                let _ = self.check_breaker(who, now);
            }
        }
    }

    /// Refuse text that looks like a credential, carries a canary or matches a private term, and keep a record of the
    /// refusal. `may_pause` is asked on a canary hit only: whether the room may be paused (`may_write`, #2337).
    pub(super) fn refuse_text(
        &self,
        who: &Principal,
        (room, operation): (&str, &str),
        (text, may_pause): (&str, &dyn Fn() -> bool),
    ) -> Result<()> {
        check_no_credentials(text)
            .and_then(|()| self.check_canary(who, (room, text), may_pause))
            .and_then(|()| self.check_scrub(room, text))
            .inspect_err(|e| self.note_refusal(who, (room, operation), e))
    }

    /// An administrative act that sets one policy `(key, value)`; the act is `(action, target)` as `administer` has it.
    fn administer_policy(
        &self,
        who: &Principal,
        act: (&str, &str),
        (key, value): (&str, Option<&str>),
    ) -> Result<()> {
        self.administer(who, act, |now| {
            self.store.policy_set(key, value, now)?;
            Ok(String::new())
        })
    }

    /// Set a room's label.
    pub fn admin_set_room_label(&self, who: &Principal, room: &str, label: &str) -> Result<()> {
        check_room(room)?;
        known_label(&self.chain()?, label)?;
        self.administer_policy(
            who,
            ("label", &format!("{room}={label}")),
            (&format!("label:{room}"), Some(label)),
        )?;
        self.plant_on_label(who, room, label)
    }

    /// Seal a label: from now on a message under it is stored encrypted under the label's own key, and a principal
    /// without that key can neither read nor write it (#160). The lowest label cannot be sealed, because everyone
    /// holds it. The messages already under the label are sealed in the same transaction (#378), which needs the
    /// label's key in this process (`use_label_keys`) when there are any; `admin_seal_label_keep_plain` leaves them.
    /// Returns how many earlier texts were converted.
    pub fn admin_seal_label(&self, who: &Principal, label: &str) -> Result<usize> {
        self.check_sealable(label)?;
        let mut converted = 0;
        self.administer(who, ("seal-label", label), |now| {
            converted = self.store.mark_label_sealed_converting(label, now)?;
            Ok(format!("converted {converted} earlier text(s)"))
        })?;
        Ok(converted)
    }

    /// Seal a label as `admin_seal_label` does, but leave the messages already under it as plain text (`--keep-plain`).
    pub fn admin_seal_label_keep_plain(&self, who: &Principal, label: &str) -> Result<()> {
        self.check_sealable(label)?;
        self.administer_policy(
            who,
            ("seal-label", label),
            (&format!("sealed:{label}"), Some("1")),
        )
    }

    /// A label that can be sealed: a known label other than the lowest. A policy lookup; it changes nothing.
    pub fn check_sealable(&self, label: &str) -> Result<()> {
        let chain = self.chain()?;
        known_label(&chain, label)?;
        if label == chain.lowest() {
            return Err(Error::Invalid(format!(
                "{label} is the lowest label and everyone holds it, so it cannot be sealed",
                label = shown(label)
            )));
        }
        if label.len() > crate::keys::MAX_SEALABLE_LABEL_LEN {
            return Err(Error::Invalid(format!(
                "label {} is too long to seal: its key name, and the name a rotation keeps its new key under, must fit \
                 the {} character key name limit, so a sealed label has at most {} characters",
                shown(label),
                crate::keys::MAX_KEY_NAME_LEN,
                crate::keys::MAX_SEALABLE_LABEL_LEN
            )));
        }
        if let Some(other) = crate::keys::label_key_conflict(chain.names(), label) {
            return Err(Error::Invalid(key_name_conflict(label, other)));
        }
        Ok(())
    }

    /// Every sealed label, lowest first.
    pub fn sealed_labels(&self) -> Result<Vec<String>> {
        let chain = self.chain()?;
        let mut out = Vec::new();
        for label in chain.names() {
            if self.store.policy_get(&format!("sealed:{label}"))?.is_some() {
                out.push(label.clone());
            }
        }
        Ok(out)
    }

    /// The sealed labels `member`'s clearance reaches: the keys it may be given.
    pub fn sealed_labels_within(&self, member: &str) -> Result<Vec<String>> {
        let chain = self.chain()?;
        let clearance = self.clearance_of(member)?;
        Ok(self
            .sealed_labels()?
            .into_iter()
            .filter(|l| chain.dominates(&clearance, l))
            .collect())
    }

    /// Hand this process the label keys it holds (in memory only). A sealed label it has no key for stays sealed.
    pub fn use_label_keys(&self, keys: crate::keys::LabelKeys) {
        self.store.set_label_keys(keys);
    }

    /// Whether an agent may be given `label` as its clearance: a known label no higher than the agent cap.
    pub(super) fn check_grantable(&self, label: &str) -> Result<()> {
        let chain = self.chain()?;
        known_label(&chain, label)?;
        let cap = self.cap(&chain)?;
        if !chain.dominates(&cap, label) {
            return Err(Error::Refused {
                rule: "agent-cap".into(),
                reason: format!(
                    "no agent may hold {label}: the agent cap is {cap}",
                    label = shown(label),
                    cap = shown(&cap)
                ),
            });
        }
        Ok(())
    }

    /// Set a member's clearance, at most the agent cap: `secret` is out of every agent's reach (D4).
    pub fn admin_set_clearance(&self, who: &Principal, member: &str, label: &str) -> Result<()> {
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        // a facilitator is refused for its role, not for the cap (#190)
        self.refuse_facilitator(who, "clear")?;
        self.check_grantable(label)?;
        self.administer_policy(
            who,
            ("clear", &format!("{member}={label}")),
            (&format!("clearance:{member}"), Some(label)),
        )
    }

    /// Set the highest clearance an agent may hold: below the top level of the chain.
    pub fn admin_set_cap(&self, who: &Principal, label: &str) -> Result<()> {
        let chain = self.chain()?;
        known_label(&chain, label)?;
        if label == chain.highest() {
            return Err(Error::Invalid(format!(
                "the agent cap must be below {label}, the top level",
                label = shown(label)
            )));
        }
        self.administer_policy(who, ("cap", label), ("cap", Some(label)))
    }

    /// Replace the label order. The cap goes back to its default; a label stored under the old order that the new
    /// one lacks refuses everyone until it is set again.
    pub fn admin_set_label_chain(&self, who: &Principal, names: &[&str]) -> Result<()> {
        let chain = LabelChain::new(names).map_err(Error::Invalid)?;
        // labels whose keys could not be told apart would each need a key of their own once sealed (#2253)
        for label in names {
            if let Some(other) = crate::keys::label_key_conflict(names, label) {
                return Err(Error::Invalid(key_name_conflict(label, other)));
            }
        }
        self.administer(who, ("chain", &chain.to_text()), |now| {
            self.store
                .policy_set("chain", Some(&chain.to_text()), now)?;
            self.store.policy_set("cap", None, now)?;
            Ok(String::new())
        })
    }

    /// The label order and the agent cap, read-only and any member's (decision on #740). It lists the levels and the
    /// cap, never a room, a clearance or a rule; setting either stays a floor act at a terminal.
    pub fn label_order(&self, who: &Principal) -> Result<(Vec<String>, String)> {
        check_member(who)?;
        self.check_guard(who, &Operation::admin("label-order", ""))?;
        let chain = self.chain()?;
        let cap = self.cap(&chain)?;
        Ok((chain.names().to_vec(), cap))
    }

    /// The caller's own latest refusals, newest first: rule, room, operation and time, never the text. It reads only
    /// the caller's rows, so no other member's refusal is ever returned, and it takes no guard: a member stopped by
    /// the breaker or a pause can still read why (#678).
    pub fn my_refusals(&self, who: &Principal, limit: usize) -> Result<Vec<RefusalRecord>> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        self.store.refusals_of(&who.member, limit)
    }

    /// The latest refused calls, newest first.
    pub fn admin_refusals(&self, who: &Principal, limit: usize) -> Result<Vec<RefusalRecord>> {
        check_member(who)?;
        self.check_guard(
            who,
            &Operation::Admin {
                action: "refusals".into(),
                target: String::new(),
            },
        )?;
        self.store.refusals(limit)
    }
}

pub(super) fn known_label(chain: &LabelChain, label: &str) -> Result<()> {
    match chain.rank(label) {
        Some(_) => Ok(()),
        None => Err(Error::Invalid(format!(
            "unknown label {}; the levels are {}",
            shown(label),
            chain.to_text()
        ))),
    }
}

//! Administrative acts (`klatch admin`, R11): close or reopen a room, pause or resume every room, remove or allow a
//! member, and read the audit. Who may call them is decided by the caller; the gateway only asks the guard and keeps
//! a record of each act.

use super::*;
use crate::store::{NewAudit, NewMessage};

impl<S: Store> Gateway<S> {
    /// One administrative act: ask the guard, do it, and keep a record. Who may administer is decided by the
    /// caller (the CLI today: a real terminal with no agent session above it) and later by a guard and roles.
    pub(super) fn administer(
        &self,
        who: &Principal,
        (action, target): (&str, &str),
        act: impl FnOnce(i64) -> Result<String>,
    ) -> Result<()> {
        check_member(who)?;
        self.check_guard(
            who,
            &Operation::Admin {
                action: action.into(),
                target: target.into(),
            },
        )?;
        let now = self.now();
        let outcome = act(now)?;
        // an act of an admin agent says whose it was; the human's acts (no role) stay as they were
        let outcome = match self.is_admin_agent(&who.member)? {
            true => format!("by {}; {outcome}", who.member),
            false => outcome,
        };
        self.store
            .record_audit(&NewAudit::new(action, target, &outcome), now)
    }

    /// Make a room read-only, or open it again.
    pub fn admin_close_room(&self, who: &Principal, room: &str, closed: bool) -> Result<()> {
        check_room(room)?;
        let action = if closed { "close" } else { "reopen" };
        self.administer(who, (action, room), |now| {
            self.store
                .set_room_state(room, closed.then_some("closed"), now)?;
            Ok(String::new())
        })
    }

    /// Stop every room, or start them again.
    pub fn admin_pause(&self, who: &Principal, paused: bool) -> Result<()> {
        let action = if paused { "pause" } else { "resume" };
        self.administer(who, (action, "*"), |now| {
            self.store
                .set_room_state("*", paused.then_some("paused"), now)?;
            Ok(String::new())
        })
    }

    /// Take a member out of a room (`*` for every room it is in), release its claims there and refuse it there
    /// until it is allowed again.
    pub fn admin_remove_member(&self, who: &Principal, room: &str, member: &str) -> Result<()> {
        if room != "*" {
            check_room(room)?;
        }
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        self.administer(who, ("remove", &format!("{room}/{member}")), |now| {
            let rooms = if room == "*" {
                self.store.rooms_of(member)?
            } else {
                vec![room.to_string()]
            };
            let mut released = 0;
            for r in &rooms {
                released += self.store.remove_member(r, member, now)?;
            }
            self.store.block_member(room, member, now)?;
            Ok(format!(
                "removed from {} room(s), {released} claim(s) released",
                rooms.len()
            ))
        })
    }

    /// Let go of the one live claim on exactly `path` in `room`, whoever holds it (#1725), through the store's own
    /// release, so the holder's other claims stay. Refused when no live claim is on that path. The audit row names the
    /// room, the path and the holder, never the claim's reason.
    pub fn admin_release_claim(&self, who: &Principal, room: &str, path: &str) -> Result<()> {
        check_room(room)?;
        check_release_path(path)?;
        let path = crate::domain::canonical_claim_path(path);
        self.administer(who, ("release-claim", &format!("{room}/{path}")), |now| {
            let held = self
                .store
                .claims(room, now)?
                .into_iter()
                .find(|c| c.path == path)
                .ok_or_else(|| {
                    Error::NotFound(format!(
                        "no live claim on {} in {}",
                        shown(&path),
                        shown(room)
                    ))
                })?;
            self.store.release_at(room, &held.owner, &path, now)?;
            Ok(format!("held by {}", shown(&held.owner)))
        })
    }

    /// End exactly ask `n` of `room` as the human's close (#1725): the standard `closed #N unresolved` word, posted as
    /// the human (`HUMAN_CLOSER`), so the board, `klatch asks` and the usage statistics read it through the one close
    /// fold (`close_counts`), a `review:` ask included. Refused when `n` is not an open ask of the room. The audit row
    /// names the room, the number and the asker, never the ask's text.
    pub fn admin_close_ask(&self, who: &Principal, room: &str, n: i64) -> Result<()> {
        check_room(room)?;
        if n < 1 {
            return Err(Error::Invalid("an ask number is 1 or more".into()));
        }
        self.administer(who, ("close-ask", &format!("{room}/{n}")), |now| {
            let ask = self
                .store
                .open_asks(room, now)?
                .into_iter()
                .find(|a| a.seq == n)
                .ok_or_else(|| {
                    Error::NotFound(format!("#{n} is not an open ask in {}", shown(room)))
                })?;
            let label = self.room_label(room)?;
            let body = format!("closed #{n} unresolved");
            let message = NewMessage::new(
                (room, crate::domain::HUMAN_CLOSER),
                crate::domain::Attribution::Unattributed,
                &label,
                &body,
            );
            let posted = self.store.post_as(&message, now)?;
            // a post marks its sender present; the human is no member of the room (nobody could reach it, and it
            // would count as one that never read), so the row the post made goes again. Only a row: no claim, no
            // cursor and no block belongs to the reserved name.
            self.store
                .remove_member(room, crate::domain::HUMAN_CLOSER, now)?;
            self.notifier
                .posted(room, posted.seq, crate::domain::HUMAN_CLOSER);
            self.ask_exits_after_post(room, (&body, None));
            Ok(format!("asker {}", shown(&ask.sender)))
        })
    }

    /// The person's own `directive:` to `room` (#3063): posted as the human (`HUMAN_CLOSER`), verified, because the
    /// terminal proved who typed it. A floor act, so no agent can give it. The audit row names the room and the
    /// number, never the text.
    pub fn admin_directive(&self, who: &Principal, room: &str, text: &str) -> Result<()> {
        check_room(room)?;
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid("a directive needs a text".into()));
        }
        let body = format!("{} {text}", crate::domain::DIRECTIVE_PREFIX);
        self.check_post_size(&body)?;
        self.administer(who, ("directive", room), |now| {
            let label = self.room_label(room)?;
            let message = NewMessage::new(
                (room, crate::domain::HUMAN_CLOSER),
                crate::domain::Attribution::Verified,
                &label,
                &body,
            );
            let posted = self.store.post_as(&message, now)?;
            // as for the human's close: the post marks its sender present, and the human is no member
            self.store
                .remove_member(room, crate::domain::HUMAN_CLOSER, now)?;
            self.notifier
                .posted(room, posted.seq, crate::domain::HUMAN_CLOSER);
            Ok(format!("message #{}", posted.seq))
        })
    }

    /// Lift a removal.
    pub fn admin_allow_member(&self, who: &Principal, room: &str, member: &str) -> Result<()> {
        if room != "*" {
            check_room(room)?;
        }
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        self.administer(who, ("allow", &format!("{room}/{member}")), |now| {
            let tripped = room == "*"
                && self
                    .store
                    .policy_get(&format!("trip:member:{member}"))?
                    .is_some();
            if tripped {
                self.store
                    .policy_set(&format!("trip:member:{member}"), None, now)?;
            }
            if self.store.unblock_member(room, member)? || tripped {
                Ok(String::new())
            } else {
                Err(Error::NotFound(format!(
                    "{member} is not removed from {room}",
                    room = shown(room),
                    member = shown(member)
                )))
            }
        })
    }

    /// Record an administrative act that was carried out outside the gateway (a key was shown, restored or rotated), so
    /// it is in the audit like every other. It asks the guard like any admin act.
    pub fn admin_note(
        &self,
        who: &Principal,
        (action, target): (&str, &str),
        outcome: &str,
    ) -> Result<()> {
        self.administer(who, (action, target), |_| Ok(outcome.to_string()))
    }

    /// Ask the guard whether `who` may do the keystore act `action` (#1233), BEFORE it touches the key or the store
    /// file: the keystore family acts outside the gateway (`custody`), so this is its one gate, the same guard and the
    /// same role check as every other admin act. It records nothing itself; each act writes its own audit row, and
    /// a refusal is kept in the refusals like any other.
    pub fn admin_authorize(&self, who: &Principal, action: &str, target: &str) -> Result<()> {
        check_member(who)?;
        self.check_guard(who, &Operation::admin(action, target))
    }

    /// The latest administrative acts, newest first.
    pub fn admin_audit(
        &self,
        who: &Principal,
        limit: usize,
    ) -> Result<Vec<crate::domain::AuditRecord>> {
        check_member(who)?;
        self.check_guard(
            who,
            &Operation::Admin {
                action: "audit".into(),
                target: String::new(),
            },
        )?;
        self.store.audit_log(limit)
    }

    /// The latest acts as `admin_audit` gives them, with the operational `forwarded-ignored` note left out and counted
    /// (`only: None`), or only the rows of one action (`only: Some(action)`, a name of the action charset). The same
    /// admin check as `admin_audit` (#1490).
    pub fn admin_audit_page(
        &self,
        who: &Principal,
        limit: usize,
        only: Option<&str>,
    ) -> Result<crate::store::AuditPage> {
        check_member(who)?;
        self.check_guard(
            who,
            &Operation::Admin {
                action: "audit".into(),
                target: String::new(),
            },
        )?;
        if let Some(action) = only {
            super::checks::check_audit_action(action)?;
        }
        self.store.audit_page(limit, only)
    }

    /// The stops, before any policy: a member the breaker stopped or the admin removed, a paused gateway, and a room
    /// the admin closed or a tripwire paused (a closed room stays readable).
    pub(super) fn check_stops(&self, who: &Principal, room: &str, op: &Operation) -> Result<()> {
        let refuse = |rule: &str, reason: String| {
            Err(Error::Refused {
                rule: rule.into(),
                reason,
            })
        };
        if let Some(why) = self
            .store
            .policy_get(&format!("trip:member:{}", who.member))?
        {
            return refuse("breaker", why);
        }
        if self.store.is_blocked(room, &who.member)? {
            return refuse(
                "admin-block",
                format!(
                    "you were removed from room {room} by the admin",
                    room = shown(room)
                ),
            );
        }
        if self.store.room_state("*")?.as_deref() == Some("paused") {
            return refuse("admin-pause", "rooms are paused by the admin".into());
        }
        if !op.changes_a_closed_room() {
            return Ok(());
        }
        match self.store.room_state(room)?.as_deref() {
            Some("closed") => refuse(
                "admin-close",
                format!(
                    "room {room} is closed by the admin; it is read-only",
                    room = shown(room)
                ),
            ),
            Some("tripped") => refuse(
                "tripwire",
                format!(
                    "room {room} is paused by a tripwire; it is read-only until an admin reopens it",
                    room = shown(room)
                ),
            ),
            _ => Ok(()),
        }
    }
}

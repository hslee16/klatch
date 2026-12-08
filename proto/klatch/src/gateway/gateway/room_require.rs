//! A room can require a harness capability (#61, DESIGN section 20 rule 2). The human sets the requirement as the
//! policy key `room:ROOM:require` (`refuse:wake,pre-action-enforcement` or `flag:wake`); a join from a harness that
//! lacks a required capability is refused, or admitted and recorded, by the mode. A caller that names no harness is
//! the generic floor. A stored value this build cannot read (an unknown capability or mode, a hand-written key)
//! refuses every joiner whatever the mode: unknown is never satisfied.
//!
//! The harness is judged on a join only, so in a `refuse` room no other call may put a member on the list: every call
//! that would write a member row asks `check_seat` first (#2427). A member already on the list is not judged again.

use super::*;
use crate::domain::NEXT_STEP;
use crate::harness::{Admission, Harness, Mode, Requirement, negotiate};
use crate::store::NewRefusal;

const SUFFIX: &str = "require";
const REFUSE_RULE: &str = "harness-capability";
const FLAG_RULE: &str = "harness-flagged";

fn key(room: &str) -> String {
    format!("room:{room}:{SUFFIX}")
}

impl<S: Store> Gateway<S> {
    /// The room's requirement: `None` when it has none, an error when the stored text cannot be read.
    pub(crate) fn room_requirement(&self, room: &str) -> Result<Option<Requirement>> {
        match self.store.policy_get(&key(room))? {
            None => Ok(None),
            Some(text) => Requirement::parse(&text)
                .map(Some)
                .map_err(|why| Error::Refused {
                    rule: REFUSE_RULE.into(),
                    reason: format!(
                        "room {room} has a harness requirement this build cannot read ({}), so no one can join; {NEXT_STEP}ask the admin to run room-require again",
                        crate::domain::shown(&why), room = shown(room)
                    ),
                }),
        }
    }

    /// Only the human: require harness capabilities of a room (`refuse:CAPS` or `flag:CAPS`), or with `None` lift the
    /// requirement. An unknown capability or mode is refused here as invalid.
    pub fn admin_set_room_require(
        &self,
        who: &Principal,
        room: &str,
        spec: Option<&str>,
    ) -> Result<()> {
        check_room(room)?;
        let parsed = spec
            .map(|s| Requirement::parse(s).map_err(Error::Invalid))
            .transpose()?;
        let target = format!(
            "{room} {}",
            parsed
                .as_ref()
                .map_or("off".to_string(), Requirement::render)
        );
        self.administer(who, ("room-require", &target), |now| {
            let text = parsed.as_ref().map(Requirement::render);
            self.store.policy_set(&key(room), text.as_deref(), now)?;
            Ok(String::new())
        })
    }

    /// Join `room` as a member whose harness is `harness`. Refused (rule `harness-capability`, recorded) when the
    /// room requires a capability the harness lacks in `refuse` mode; admitted and recorded (`harness-flagged`) in
    /// `flag` mode. The adapter is an untrusted conveyor: this checks what it declares, not whether it told the truth.
    pub fn join_with_harness(
        &self,
        who: &Principal,
        room: &str,
        harness: &dyn Harness,
    ) -> Result<Admission> {
        self.admit(who, room, Operation::Join { room: room.into() })?;
        let admission = self.harness_admission(who, room, harness)?;
        let created = self.check_creation(who, room)?;
        self.write_noting_creation((who, room), created, || {
            self.store.join(room, &who.member, self.now())
        })?;
        Ok(admission)
    }

    /// Before a call that is not a join writes `who` a member row in `room` (a post, a read or a wait position, an
    /// acknowledgement, a status, a mute): in a `refuse` room, and in one whose requirement this build cannot read,
    /// only a member already on the list may, because only a join judged its harness (#2427). Refused with rule
    /// `harness-capability`, recorded under `operation`. A member seated before the requirement was set stays.
    pub(super) fn check_seat(
        &self,
        who: &Principal,
        (room, operation): (&str, &str),
    ) -> Result<()> {
        let refusal = match self.room_requirement(room) {
            Ok(None) => return Ok(()),
            Ok(Some(req)) if req.mode == Mode::Flag => return Ok(()),
            Ok(Some(_)) => Error::Refused {
                rule: REFUSE_RULE.into(),
                reason: format!(
                    "room {room} requires harness capabilities, which are checked when a member joins, and you have not joined it; {NEXT_STEP}run `klatch join {room}` (a harness that lacks one is refused there)",
                    room = shown(room)
                ),
            },
            Err(e) => e,
        };
        if self
            .store
            .members(room)?
            .iter()
            .any(|m| m.name == who.member)
        {
            return Ok(());
        }
        self.note_refusal(who, (room, operation), &refusal);
        Err(refusal)
    }

    /// The decision for one joiner, with its record. Called after the generic checks and before the member is stored.
    fn harness_admission(
        &self,
        who: &Principal,
        room: &str,
        harness: &dyn Harness,
    ) -> Result<Admission> {
        let req = match self.room_requirement(room) {
            Ok(None) => {
                self.note_advisory(room, &who.member, false)?;
                return Ok(Admission::Admit);
            }
            Ok(Some(req)) => req,
            Err(e) => {
                self.note_refusal(who, (room, "join"), &e);
                return Err(e);
            }
        };
        let admission = negotiate(&req, harness);
        match &admission {
            Admission::Admit => self.note_advisory(room, &who.member, false)?,
            Admission::Flag(_) => {
                self.note_advisory(room, &who.member, true)?;
                self.store.record_refusal(
                    &NewRefusal::new(&who.member, room, "join", FLAG_RULE),
                    self.now(),
                )?;
            }
            Admission::Refuse(_) => {
                let e = Error::Refused {
                    rule: REFUSE_RULE.into(),
                    reason: admission.say(room, harness, &req),
                };
                self.note_refusal(who, (room, "join"), &e);
                return Err(e);
            }
        }
        Ok(admission)
    }

    /// Remember (or forget) that `member` was admitted to `room` in flag mode, so `who` and the board can show it as
    /// advisory (#878). The latest admission decides: a clean rejoin clears it. Only writes when the mark changes.
    fn note_advisory(&self, room: &str, member: &str, flagged: bool) -> Result<()> {
        let key = format!("{}{member}", advisory_prefix(room));
        let present = self.store.policy_get(&key)?.is_some();
        if flagged != present {
            self.store
                .policy_set(&key, flagged.then_some("flag"), self.now())?;
        }
        Ok(())
    }
}

/// The policy key prefix of a room's advisory marks (`room:ROOM:advisory:MEMBER`).
pub(super) fn advisory_prefix(room: &str) -> String {
    format!("room:{room}:advisory:")
}

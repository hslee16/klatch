//! Direct messages (D3, ticket #43): a two-member room made on first use. Its label is the lower of the two
//! members' clearances, worked out at each call so a change of clearance applies at once. It goes through the same
//! post path as any room: same checks, audit and receipts.

use super::facilitator::NeedInfo;
use super::*;
use crate::domain::{DM_PREFIX, dm_room};
use crate::store::Seat;

impl<S: Store> Gateway<S> {
    /// The two members of a direct-message room, if `room` is one.
    pub(super) fn dm_pair(&self, room: &str) -> Result<Option<(String, String)>> {
        let pair = self.store.policy_get(&format!("dm:{room}"))?;
        Ok(pair.and_then(|p| {
            let (a, b) = p.split_once(',')?;
            Some((a.to_string(), b.to_string()))
        }))
    }

    /// The other member of `room` when it is a direct message the gateway made and `who` is one of its two members
    /// (#1192). The name comes from the policy record `dm` wrote, and is checked again here.
    pub(super) fn dm_peer(&self, who: &Principal, room: &str) -> Result<Option<String>> {
        Ok(self.dm_pair(room)?.and_then(|(a, b)| {
            let peer = if a == who.member {
                b
            } else if b == who.member {
                a
            } else {
                return None;
            };
            valid_name(&peer).then_some(peer)
        }))
    }

    /// Only the two members use a direct-message room, and a name made like one that `dm` did not make is reserved.
    pub(super) fn check_dm(&self, who: &Principal, room: &str) -> Result<()> {
        match self.dm_pair(room)? {
            Some((a, b)) if who.member == a || who.member == b => Ok(()),
            Some(_) => Err(Error::Refused {
                rule: "dm-members".into(),
                reason: format!(
                    "room {room} is a direct message between two other members",
                    room = shown(room)
                ),
            }),
            None if room.starts_with(DM_PREFIX) => Err(Error::Refused {
                rule: "dm-reserved".into(),
                reason: format!("room names starting {DM_PREFIX} are for direct messages"),
            }),
            None => Ok(()),
        }
    }

    /// Record that `room` is the direct message of `who` and `to`, or refuse when it is recorded for another pair
    /// (#2349). Two pairs of dotted names can make one room name, so a record that names one member of the call is not
    /// enough: the text would reach the other member of the recorded pair instead of `to`. The look and the write are
    /// one step, so of two such pairs starting at once the second cannot replace the first one's record.
    /// Returns whether this call wrote the record, so a refused first message can take it back (#2342).
    fn claim_dm_pair(&self, who: &Principal, to: &str, room: &str) -> Result<bool> {
        let (a, b) = if who.member.as_str() <= to {
            (who.member.as_str(), to)
        } else {
            (to, who.member.as_str())
        };
        let (key, pair) = (format!("dm:{room}"), format!("{a},{b}"));
        let (mut other, mut made) = (false, false);
        self.store
            .atomically(&mut || match self.store.policy_get(&key)? {
                Some(standing) => {
                    (other, made) = (standing != pair, false);
                    Ok(())
                }
                None => {
                    made = true;
                    self.store.policy_set(&key, Some(&pair), self.now())
                }
            })?;
        if !other {
            return Ok(made);
        }
        let refused = Error::Refused {
            rule: "dm-members".into(),
            reason: format!(
                "room {room} is the direct message of another pair of names; nothing was sent",
                room = shown(room)
            ),
        };
        self.note_refusal(who, (room, "dm"), &refused);
        Err(refused)
    }

    /// Send `body` to member `to` in the room the two share, made on first use. The room's ceiling is the lower of
    /// their clearances; `label` may go lower. Returns the room, which both members can `read` and `wait` on.
    pub fn dm(
        &self,
        who: &Principal,
        to: &str,
        body: &str,
        label: Option<&str>,
    ) -> Result<(String, Posted)> {
        check_member(who)?;
        if !valid_name(to) || to == who.member {
            return Err(Error::Invalid(
                "a direct message goes to one other member by name".into(),
            ));
        }
        let room = dm_room(&who.member, to);
        // a facilitator's one DM (#902): the form, the state and the capability are judged before anything is made
        if self.is_facilitator(&who.member)? {
            return self.facilitator_dm(who, (to, &room), body, label);
        }
        let posted = self.send_dm(who, to, &room, body, label)?;
        Ok((room, posted))
    }

    /// A facilitator's need-info message. The look at the earlier need-info and at whether the room is new, the pair
    /// record, the post and the audit rows are one write transaction (#2517): of two sends at the same moment the
    /// second waits for the lock and then sees the first, so the ask has one need-info and the room one creation row.
    /// A refusal is kept (its record is written inside the step) and returned after the commit; any other error rolls
    /// the step back.
    fn facilitator_dm(
        &self,
        who: &Principal,
        (to, room): (&str, &str),
        body: &str,
        label: Option<&str>,
    ) -> Result<(String, Posted)> {
        let mut sent = None;
        let mut refused = None;
        self.store.atomically(&mut || {
            (sent, refused) = (None, None);
            let step = || {
                let created = self.check_facilitator_dm(who, NeedInfo::new(to, room, body))?;
                let posted = self.send_dm(who, to, room, body, label)?;
                self.audit_facilitator_dm(who, NeedInfo::new(to, room, body), created)?;
                Ok(posted)
            };
            match step() {
                Ok(posted) => sent = Some(posted),
                Err(e @ Error::Refused { .. }) => refused = Some(e),
                Err(e) => return Err(e),
            }
            Ok(())
        })?;
        match (sent, refused) {
            (Some(posted), _) => Ok((room.to_string(), posted)),
            (None, Some(e)) => Err(e),
            (None, None) => Err(Error::Backend("the store did not run the send".into())),
        }
    }

    /// Record the pair, post, and seat both members: what every direct message does once it is allowed. The record
    /// and the post are one write transaction (#2342): when the post is refused (stops, role, credential, rate, text)
    /// a record this call made is taken back, so a refused dm leaves no pair record, whatever the recipient name. The
    /// refusal's own record is kept, as for any refused post. Any other error rolls the step back.
    fn send_dm(
        &self,
        who: &Principal,
        to: &str,
        room: &str,
        body: &str,
        label: Option<&str>,
    ) -> Result<Posted> {
        let (mut sent, mut refused) = (None, None);
        self.store.atomically(&mut || {
            (sent, refused) = (None, None);
            let made = match self.claim_dm_pair(who, to, room) {
                Ok(made) => made,
                // kept like the facilitator's refusals: the record of it is written, and nothing else
                Err(e @ Error::Refused { .. }) => {
                    refused = Some(e);
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            // taken before the post, so the recipient's seat is never newer than the first message and receipts list it
            let before = self.now();
            match self.post_labeled(who, (room, body, label)) {
                Ok(posted) => {
                    self.store.join(room, &who.member, self.now())?;
                    // a seat, not presence: the recipient ran nothing (#2326)
                    self.store.seat(Seat::new(room, to), before)?;
                    sent = Some(posted);
                }
                Err(e @ Error::Refused { .. }) => {
                    if made {
                        self.store
                            .policy_set(&format!("dm:{room}"), None, self.now())?;
                    }
                    refused = Some(e);
                }
                Err(e) => return Err(e),
            }
            Ok(())
        })?;
        match (sent, refused) {
            (Some(posted), _) => Ok(posted),
            (None, Some(e)) => Err(e),
            (None, None) => Err(Error::Backend("the store did not run the send".into())),
        }
    }
}

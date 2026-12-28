//! A test-only `Store` that implements the eleven methods the trait requires and none of the optional ones. It is a
//! fixture, not a backend: the trait-default tests (a store that declares nothing is refused, the security defaults
//! are errors) and the faulty doubles of #956 need a store with exactly that shape, which SQLite cannot be. It was
//! the in-memory spike of #73; the spike was retired (#1579) and no import, conformance run or claim of being a
//! second backend is kept for it.

use super::*;
use crate::domain::{Claim, Error, MemberInfo, Message, Posted, Result, claim_overlaps};
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Default)]
struct Room {
    messages: Vec<Message>,
    members: BTreeMap<String, (i64, i64)>, // name -> (last_seen, last_seq)
    claims: Vec<(Claim, i64)>,             // claim, expires
}

#[derive(Default)]
pub struct MinimalStore {
    rooms: RefCell<BTreeMap<String, Room>>,
    next: RefCell<u64>,
}

impl MinimalStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// What `read` makes of a room, or the default when the room does not exist.
    fn with_room<T: Default>(&self, room: &str, read: impl FnOnce(&Room) -> T) -> T {
        self.rooms.borrow().get(room).map(read).unwrap_or_default()
    }
}

/// Whether two claim scopes collide: the same scope, or either one is the shared `*`.
fn scopes_collide(a: &str, b: &str) -> bool {
    a == b || a == "*" || b == "*"
}

/// The error for the first live claim of someone else that `q` collides with, if any.
fn conflict_with(claims: &[(Claim, i64)], q: &ClaimRequest, now: i64) -> Option<Error> {
    claims
        .iter()
        .find(|(c, _)| {
            c.owner != q.owner
                && scopes_collide(&c.scope, q.scope)
                && claim_overlaps(&c.path, q.path)
        })
        .map(|(c, exp)| Error::Conflict {
            path: c.path.clone(),
            owner: c.owner.clone(),
            secs_left: exp - now,
            held_secs: 0,
            deadlock: false,
            cycle: vec![],
            via: String::new(),
        })
}

impl MessageStore for MinimalStore {
    fn join(&self, room: &str, member: &str, now: i64) -> Result<()> {
        let mut rooms = self.rooms.borrow_mut();
        let r = rooms.entry(room.to_string()).or_default();
        let e = r.members.entry(member.to_string()).or_insert((now, 0));
        e.0 = now;
        Ok(())
    }

    fn seat(&self, at: Seat, _now: i64) -> Result<()> {
        let mut rooms = self.rooms.borrow_mut();
        let r = rooms.entry(at.room.to_string()).or_default();
        r.members.entry(at.member.to_string()).or_insert((0, 0));
        Ok(())
    }

    fn post_as(&self, m: &NewMessage, now: i64) -> Result<Posted> {
        self.join(m.room, m.sender, now)?;
        let mut rooms = self.rooms.borrow_mut();
        let r = rooms.get_mut(m.room).unwrap();
        let seq = r.messages.len() as i64 + 1;
        let mut n = self.next.borrow_mut();
        *n += 1;
        let id = format!("{:026}", *n);
        r.messages.push(Message {
            id: id.clone(),
            seq,
            sender: m.sender.to_string(),
            attribution: m.attribution,
            label: m.label.to_string(),
            body: m.body.to_string(),
            ts: now,
            kind: m.kind.map(String::from),
            payload: m.payload.map(String::from),
            advisory: false,
            directive: false,
            scope: None,
            refs: Vec::new(),
        });
        Ok(Posted { id, seq })
    }

    fn read(&self, at: Seat, advance: bool, now: i64) -> Result<Vec<Message>> {
        let mut rooms = self.rooms.borrow_mut();
        let r = rooms.entry(at.room.to_string()).or_default();
        let e = r.members.entry(at.member.to_string()).or_insert((now, 0));
        e.0 = now;
        let out: Vec<Message> = r
            .messages
            .iter()
            .filter(|m| m.seq > e.1 && m.sender != at.member)
            .cloned()
            .collect();
        if advance {
            e.1 = r.messages.len() as i64;
        }
        Ok(out)
    }

    fn tail(&self, room: &str, after_seq: i64, limit: usize) -> Result<Vec<Message>> {
        Ok(self.with_room(room, |r| {
            r.messages
                .iter()
                .filter(|m| m.seq > after_seq)
                .take(limit)
                .cloned()
                .collect()
        }))
    }

    fn head(&self, room: &str) -> Result<i64> {
        Ok(self.with_room(room, |r| r.messages.len() as i64))
    }

    fn advance_cursor(&self, at: Seat, seq: Seq, now: i64) -> Result<()> {
        let mut rooms = self.rooms.borrow_mut();
        let r = rooms.entry(at.room.to_string()).or_default();
        let head = r.messages.len() as i64;
        let e = r.members.entry(at.member.to_string()).or_insert((now, 0));
        e.0 = now;
        e.1 = e.1.max(seq.0.min(head)).max(0);
        Ok(())
    }
}
impl MemberStore for MinimalStore {
    fn members(&self, room: &str) -> Result<Vec<MemberInfo>> {
        Ok(self.with_room(room, |r| {
            r.members
                .iter()
                .map(|(n, (seen, _))| MemberInfo {
                    status_ts: 0,
                    name: n.clone(),
                    joined: 0,
                    last_seen: *seen,
                    status: None,
                    parent: None,
                    parked: None,
                    kind: None,
                    place: None,
                    mode: None,
                    advisory: false,
                    evidence: Default::default(),
                    harness_shown: None,
                    declared_harness: None,
                    seat: None,
                })
                .collect()
        }))
    }

    fn rooms_of(&self, member: &str) -> Result<Vec<String>> {
        Ok(self
            .rooms
            .borrow()
            .iter()
            .filter(|(_, r)| r.members.contains_key(member))
            .map(|(n, _)| n.clone())
            .collect())
    }
}
impl ClaimStore for MinimalStore {
    fn claim(&self, q: &ClaimRequest, now: i64) -> Result<()> {
        let mut rooms = self.rooms.borrow_mut();
        let r = rooms.entry(q.room.to_string()).or_default();
        r.claims.retain(|(_, exp)| *exp > now);
        if let Some(conflict) = conflict_with(&r.claims, q, now) {
            return Err(conflict);
        }
        r.claims
            .retain(|(c, _)| !(c.owner == q.owner && c.path == q.path));
        r.claims.push((
            Claim {
                path: q.path.to_string(),
                owner: q.owner.to_string(),
                reason: q.reason.to_string(),
                expires: now + q.ttl,
                scope: q.scope.to_string(),
                since: 0,
            },
            now + q.ttl,
        ));
        Ok(())
    }

    fn release(&self, room: &str, owner: &str, path: &str) -> Result<()> {
        if let Some(r) = self.rooms.borrow_mut().get_mut(room) {
            r.claims
                .retain(|(c, _)| !(c.owner == owner && c.path == path));
        }
        Ok(())
    }

    fn claims(&self, room: &str, now: i64) -> Result<Vec<Claim>> {
        Ok(self.with_room(room, |r| {
            r.claims
                .iter()
                .filter(|(_, exp)| *exp > now)
                .map(|(c, _)| c.clone())
                .collect()
        }))
    }
}
impl AskStore for MinimalStore {}
impl ReviewStore for MinimalStore {}
impl CredentialStore for MinimalStore {}
impl PolicyStore for MinimalStore {}
impl RoomStore for MinimalStore {
    // this fixture keeps no sealed labels, and says so here instead of by a silent default (#485)
    fn set_label_keys(&self, _keys: crate::keys::LabelKeys) {}
    fn features(&self) -> Features {
        Features::none()
    }
}

#[cfg(test)]
mod faulty;

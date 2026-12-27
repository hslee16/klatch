//! What a capped view shows first (#1405): the unread messages of a room in order of importance to the caller, and the
//! record of what a view showed when that is not a prefix of the unread messages. The classes come only from structured
//! facts (who a message is addressed to, whether the room is the caller's direct message, the ask records, the role of
//! the sender), never from the words of a message: see `domain::priority`.

use super::*;
use crate::domain::{Importance, order_by_importance};
use crate::store::Shown;
use std::collections::HashSet;

/// The ask an answer or a close message points at, if it is one and was posted after that number (#2380).
fn ask_target(m: &Message) -> Option<i64> {
    crate::domain::answer_target(&m.body)
        .or_else(|| crate::domain::closed_target(&m.body))
        .filter(|n| m.seq > *n)
}

/// What decides the class of each message for one caller: its name, whether the room is its direct message, and the
/// asks and senders the gateway worked out beforehand.
struct Reach<'a> {
    me: &'a str,
    in_dm: bool,
    answerable: HashSet<i64>,
    routed: HashSet<i64>,
    own_asks: HashSet<i64>,
    coordinators: HashSet<String>,
}

impl Reach<'_> {
    /// The class of `m`, or `None` for `Rest`.
    fn class_of(&self, m: &Message) -> Option<Importance> {
        let addressed =
            crate::domain::mentions(&m.body, self.me) || super::delivery::is_broadcast(m);
        if self.is_ask_for_me(m, addressed) || self.answers_own_ask(m) || self.is_directive(m) {
            Some(Importance::Ask)
        } else if self.in_dm {
            Some(Importance::Dm)
        } else if addressed || self.coordinators.contains(&m.sender) {
            Some(Importance::Addressed)
        } else {
            None
        }
    }

    /// A `directive:` of a coordinating role (#3063): the role gives it its authority, never the word alone.
    fn is_directive(&self, m: &Message) -> bool {
        m.sender != self.me
            && self.coordinators.contains(&m.sender)
            && m.body.starts_with(crate::domain::DIRECTIVE_PREFIX)
    }

    /// An ask that is addressed to the caller, could be answered by it, or was routed to it.
    fn is_ask_for_me(&self, m: &Message, addressed: bool) -> bool {
        crate::domain::is_ask(&m.body)
            && (addressed || self.answerable.contains(&m.seq) || self.routed.contains(&m.seq))
    }

    /// An answer or a close that points at one of the caller's own asks.
    fn answers_own_ask(&self, m: &Message) -> bool {
        ask_target(m).is_some_and(|n| self.own_asks.contains(&n))
    }
}

impl<S: Store> Gateway<S> {
    /// The class of each of `messages` for the caller, as `(seq, class)`; a message not listed is `Rest`. Reads the
    /// ask records, the room kind and the roles of the senders; moves nothing.
    pub(super) fn importances(
        &self,
        who: &Principal,
        room: &str,
        messages: &[Message],
    ) -> Result<Vec<(i64, Importance)>> {
        self.importances_in(who, &RoomAsks::new(room, self.now()), messages)
    }

    /// `importances` over the asks a digest already read (#2562).
    pub(super) fn importances_in(
        &self,
        who: &Principal,
        asks: &RoomAsks,
        messages: &[Message],
    ) -> Result<Vec<(i64, Importance)>> {
        let room = asks.room;
        let me = who.member.as_str();
        let in_dm = self.dm_peer(who, room)?.is_some();
        let answerable = self.answerable_asks(who, asks, messages)?;
        // asks the gateway addressed to the caller (#1407): routed by could_answer and the ask's structured fields, or
        // escalated to it as a coordinator
        let routed: HashSet<i64> = self.routed_asks_in(asks, me)?.into_iter().collect();
        let own_asks = self.own_asks_pointed_at(room, me, messages)?;
        let coordinators = self.coordinators_among(messages);
        let reach = Reach {
            me,
            in_dm,
            answerable,
            routed,
            own_asks,
            coordinators,
        };
        Ok(messages
            .iter()
            .filter_map(|m| reach.class_of(m).map(|class| (m.seq, class)))
            .collect())
    }

    /// The asks among `messages` that the caller could answer.
    fn answerable_asks(
        &self,
        who: &Principal,
        asks: &RoomAsks,
        messages: &[Message],
    ) -> Result<HashSet<i64>> {
        let room = asks.room;
        let me = who.member.as_str();
        let mut answerable: HashSet<i64> = HashSet::new();
        if messages
            .iter()
            .any(|m| m.sender != me && crate::domain::is_ask(&m.body))
        {
            let open = asks.get(&self.store)?;
            let now = self.now();
            // `could_answer` for the caller itself, with the guard asked once and the ask taken from the read above
            // rather than found by a read of the room for each (#2562)
            let allowed = self.authorize(who, &Operation::read(room, false)).is_ok();
            for a in open.iter().filter(|a| a.sender != me) {
                if allowed
                    && messages.iter().any(|m| m.seq == a.seq)
                    && self
                        .could_answer_of((room, me), (a.seq, Some(a)), now)
                        .is_ok_and(|c| c.could())
                {
                    answerable.insert(a.seq);
                }
            }
        }
        Ok(answerable)
    }

    /// The caller's own asks that an answer or a close among `messages` points at.
    fn own_asks_pointed_at(
        &self,
        room: &str,
        me: &str,
        messages: &[Message],
    ) -> Result<HashSet<i64>> {
        let mut own_asks: HashSet<i64> = HashSet::new();
        let mut asked: HashSet<i64> = HashSet::new();
        for m in messages {
            let Some(n) = ask_target(m).filter(|n| *n > 0 && asked.insert(*n)) else {
                continue;
            };
            if self.is_ask_of(room, me, n)? {
                own_asks.insert(n);
            }
        }
        Ok(own_asks)
    }

    /// Whether message `n` of `room` exists and is an ask sent by `me`.
    fn is_ask_of(&self, room: &str, me: &str, n: i64) -> Result<bool> {
        Ok(self
            .store
            .tail(room, n - 1, 1)?
            .into_iter()
            .next()
            .is_some_and(|ask| ask.seq == n && ask.sender == me))
    }

    /// The senders among `messages` that coordinate and can post to a room: the admin agent and the integrator (a
    /// facilitator may not post to a room at all).
    pub(super) fn coordinators_among(&self, messages: &[Message]) -> HashSet<String> {
        let mut coordinators: HashSet<String> = HashSet::new();
        let mut checked: HashSet<&str> = HashSet::new();
        for m in messages {
            if checked.insert(m.sender.as_str())
                && matches!(
                    self.role_of(&m.sender),
                    Ok(Some(Role::Admin | Role::Integrator))
                )
            {
                coordinators.insert(m.sender.clone());
            }
        }
        coordinators
    }

    /// `messages` (unread ones of `room`) in the order a capped view shows them (#1405): the caller's asks, direct
    /// messages and messages to it first, the rest after, each class in sequence order, each with its class.
    pub fn rank(
        &self,
        who: &Principal,
        room: &str,
        messages: Vec<Message>,
    ) -> Result<Vec<(Importance, Message)>> {
        self.admit(who, room, Operation::read(room, false))?;
        let classes = self.importances(who, room, &messages)?;
        let class_of = |seq: i64| {
            classes
                .iter()
                .find(|(s, _)| *s == seq)
                .map_or(Importance::Rest, |(_, c)| *c)
        };
        Ok(order_by_importance(messages, &classes)
            .into_iter()
            .map(|m| (class_of(m.seq), m))
            .collect())
    }

    /// The caller's unread messages in `room`, in the order of `rank`. Moves no cursor.
    pub fn read_ranked(&self, who: &Principal, room: &str) -> Result<Vec<(Importance, Message)>> {
        let unread = self.read(who, room, false)?;
        self.rank(who, room, unread)
    }

    /// Record that a capped view showed `seqs` (#1405). The read cursor, or for a peeking or filtered wait the wait
    /// position, moves over the longest contiguous run of shown messages; those shown beyond it are remembered, so no
    /// later call repeats them, and nothing that was not named is marked. The admission is that of a read that advances
    /// (`Read`) or of a wait (`Wait`). A librarian only looks and writes nothing, as in `read_through`.
    pub fn mark_shown(
        &self,
        who: &Principal,
        room: &str,
        channel: Shown,
        seqs: &[i64],
    ) -> Result<()> {
        self.admit(who, room, Operation::read(room, channel == Shown::Read))?;
        if self.is_new_room(room)? || self.is_librarian(&who.member)? {
            return Ok(());
        }
        self.check_seat(who, (room, "read"))?;
        let at = Seat::new(room, &who.member);
        let mut shown: Vec<i64> = seqs.to_vec();
        // a canary is never shown to a reader, and must not stop the position behind it: it counts as shown when a later
        // message was
        if let Some(&top) = seqs.iter().max() {
            let unread = match channel {
                Shown::Read => self.store.read(at, false, self.now())?,
                Shown::Wait => self.store.wait_poll(at, self.now())?,
            };
            shown.extend(
                unread
                    .iter()
                    .filter(|m| {
                        m.kind.as_deref() == Some(super::tripwire::CANARY_KIND) && m.seq < top
                    })
                    .map(|m| m.seq),
            );
        }
        let seqs: Vec<Seq> = shown.into_iter().map(Seq).collect();
        self.store.mark_shown(at, channel, &seqs, self.now())
    }
}

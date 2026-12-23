//! The delivery view (#186, DESIGN 24.1 decision 5): what hooks and the wake count show a member. `all` is the default
//! and shows everything. A member may narrow its own view to `scope`: messages from members in its own scope (its
//! repository), messages addressed to it (`@name`, or any message in a direct-message room it is in) and broadcasts
//! (`@all`). It is a view setting, not a room concept: nothing is deleted or marked read, and an explicit `read`,
//! `history` or `wait` is never narrowed, so narrowing can only delay news that is not for the member, never hide it.
//! The wake is narrower by default (#2772): it costs a model turn, so a member that never chose a view is woken only
//! by mail for it (see `wake_visible`); an explicit `all` wakes for everything.

use super::*;
use std::collections::HashMap;

const KEY: &str = "view:";
/// The word that addresses every member (`@all`).
pub(super) const BROADCAST: &str = "all";

/// The message kind of a broadcast (#674, decided on #635): a message for every member, whatever their view. The
/// word `@all` in a body still counts until clients move to the kind; `all` is a reserved name so no member collides.
pub const BROADCAST_KIND: &str = "broadcast";

/// Whether `m` is a broadcast: it has the kind `broadcast`, or (the older form) it mentions `@all`.
pub(super) fn is_broadcast(m: &Message) -> bool {
    m.kind.as_deref() == Some(BROADCAST_KIND) || crate::domain::mentions(&m.body, BROADCAST)
}

/// What a member is shown without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryView {
    /// Nothing chosen: the hook shows everything and the wake counts only mail for the member (#2772).
    Default,
    All,
    Scope,
}

/// A message that is for `member`: a mention, a broadcast, or a routed ask.
fn is_addressed(m: &Message, member: &str, routed: &[i64]) -> bool {
    crate::domain::mentions(&m.body, member) || is_broadcast(m) || routed.contains(&m.seq)
}

impl<S: Store> Gateway<S> {
    /// The caller's delivery view (`all` unless it narrowed it).
    pub fn delivery_view(&self, who: &Principal) -> Result<DeliveryView> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        Ok(
            match self.store.policy_get(&format!("{KEY}{}", who.member))? {
                Some(v) if v == "scope" => DeliveryView::Scope,
                Some(v) if v == "all" => DeliveryView::All,
                _ => DeliveryView::Default,
            },
        )
    }

    /// Set the caller's own delivery view. Only its own: the key is built from the caller's name.
    pub fn set_delivery_view(&self, who: &Principal, view: DeliveryView) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        // an explicit `all` is stored, so the wake can tell it from a member that never chose (#2772)
        // `Default` removes the stored value: the member is as if it never chose (#2781)
        let value = match view {
            DeliveryView::Scope => Some("scope"),
            DeliveryView::All => Some("all"),
            DeliveryView::Default => None,
        };
        self.store
            .policy_set(&format!("{KEY}{}", who.member), value, self.now())
    }

    /// The messages that may wake the caller (#2772). A wake costs the session a model turn, so a member that never
    /// chose a view is woken only by mail for it: an `@mention`, a broadcast, a routed ask, or any message in a
    /// direct-message room it is in. An explicit `all` wakes for every message (the old default), and `scope` keeps
    /// its meaning. The prompt hook is not narrowed by this: it shows what `delivery_view` says, and a turn is already
    /// being paid for.
    pub(super) fn wake_visible(
        &self,
        who: &Principal,
        room: &str,
        messages: Vec<Message>,
    ) -> Result<Vec<Message>> {
        // a librarian looks at everything and is never woken; a direct-message room is all for its members
        if self.dm_pair(room)?.is_some() || self.is_librarian(&who.member)? {
            return Ok(messages);
        }
        match self.store.policy_get(&format!("{KEY}{}", who.member))? {
            Some(v) if v == "all" => Ok(messages),
            Some(v) if v == "scope" => self.in_view(who, room, messages),
            _ => self.wake_on_mail(who, room, messages),
        }
    }

    /// The default wake view: only mail for the member (#2772).
    fn wake_on_mail(
        &self,
        who: &Principal,
        room: &str,
        messages: Vec<Message>,
    ) -> Result<Vec<Message>> {
        let routed = self.routed_asks_in(&RoomAsks::new(room, self.now()), &who.member)?;
        // a helper's word on an ask the member posted is news it waits for (#2772); the asks are read only
        // when one of the messages has such a word
        let mut own: Option<Vec<i64>> = None;
        let mut keep = Vec::new();
        for m in messages {
            let mut wanted = is_addressed(&m, &who.member, &routed);
            if !wanted && let Some(n) = crate::domain::helper_word_target(&m.body) {
                if own.is_none() {
                    own = Some(self.own_ask_seqs(room, &who.member)?);
                }
                wanted = own.as_ref().is_some_and(|o| o.contains(&n));
            }
            if wanted {
                keep.push(m);
            }
        }
        Ok(keep)
    }

    /// Whether `sender` shares `mine` scope; reads the sender's scope once and remembers it.
    fn scope_matches(
        &self,
        seen: &mut HashMap<String, Option<String>>,
        sender: &str,
        mine: &Option<String>,
    ) -> Result<bool> {
        let theirs = self.store.member_scope(sender)?;
        let same = theirs == *mine;
        seen.insert(sender.to_string(), theirs);
        Ok(same)
    }

    /// The numbers of the asks `member` posted in `room`.
    pub(super) fn own_ask_seqs(&self, room: &str, member: &str) -> Result<Vec<i64>> {
        Ok(self
            .store
            .words(room, &[crate::domain::ASK_PREFIX])?
            .into_iter()
            .filter(|m| m.sender == member)
            .map(|m| m.seq)
            .collect())
    }

    /// The messages the caller's view lets through. Addressed messages always pass, so a narrowed view never hides
    /// what is for the member.
    pub(super) fn in_view(
        &self,
        who: &Principal,
        room: &str,
        messages: Vec<Message>,
    ) -> Result<Vec<Message>> {
        Ok(self.split_view(who, room, messages)?.0)
    }

    /// `in_view` over the asks a digest already read (#2651).
    pub(super) fn in_view_of(
        &self,
        who: &Principal,
        asks: &RoomAsks,
        messages: Vec<Message>,
    ) -> Result<Vec<Message>> {
        Ok(self.split_view_of(who, asks, messages)?.0)
    }

    /// `in_view` with the messages it held back: what a narrowed view hides from a member is counted, never shown (#673).
    pub(super) fn split_view(
        &self,
        who: &Principal,
        room: &str,
        messages: Vec<Message>,
    ) -> Result<(Vec<Message>, Vec<Message>)> {
        self.split_view_of(who, &RoomAsks::new(room, self.now()), messages)
    }

    /// `split_view` over the asks a digest already read: a narrowed view does not read the room's asks again (#2651).
    pub(super) fn split_view_of(
        &self,
        who: &Principal,
        asks: &RoomAsks,
        messages: Vec<Message>,
    ) -> Result<(Vec<Message>, Vec<Message>)> {
        let room = asks.room;
        if self.delivery_view(who)? != DeliveryView::Scope || self.dm_pair(room)?.is_some() {
            return Ok((messages, Vec::new()));
        }
        let mine = self.store.member_scope(&who.member)?;
        let routed = self.routed_asks_in(asks, &who.member)?;
        let mut scopes: HashMap<String, Option<String>> = HashMap::new();
        let mut kept = Vec::new();
        let mut hidden = Vec::new();
        for m in messages {
            let addressed = is_addressed(&m, &who.member, &routed);
            let same_scope = match scopes.get(&m.sender) {
                Some(s) => *s == mine,
                None => self.scope_matches(&mut scopes, &m.sender, &mine)?,
            };
            if addressed || same_scope {
                kept.push(m);
            } else {
                hidden.push(m);
            }
        }
        Ok((kept, hidden))
    }

    /// How many unread messages the caller's narrowed view holds back in a room, with the newest `seq`; `None` when
    /// none (always, on the `all` view). Counts only: no sender and no text. Moves no cursor (#673).
    pub fn outside_view(&self, who: &Principal, room: &str) -> Result<Option<(usize, i64)>> {
        self.admit(who, room, Operation::read(room, false))?;
        // nothing waits in a room that was never made, and the poll would write a member row (#2339)
        if self.is_new_room(room)? {
            return Ok(None);
        }
        self.check_seat(who, (room, "read"))?;
        let unread = self
            .store
            .wake_poll(Seat::new(room, &who.member), self.now())?;
        let unread = Self::without_canary(unread);
        self.hidden_count(who, &RoomAsks::new(room, self.now()), unread)
    }

    /// The count and newest `seq` of what the view hides from `messages`. A muted room reports none: mute already
    /// holds back what is not addressed to the member.
    pub(super) fn hidden_count(
        &self,
        who: &Principal,
        asks: &RoomAsks,
        messages: Vec<Message>,
    ) -> Result<Option<(usize, i64)>> {
        if self.store.is_muted(Seat::new(asks.room, &who.member))? {
            return Ok(None);
        }
        let hidden = self.split_view_of(who, asks, messages)?.1;
        Ok(hidden
            .iter()
            .map(|m| m.seq)
            .max()
            .map(|newest| (hidden.len(), newest)))
    }
}

//! What a session needs from a gateway, as a trait (#102): the clock, the store's change token, the head and the read
//! cursor of a room, one poll of a subscription, and one plain request. A `Gateway` in the calling thread implements it
//! by calling itself; a handle to a gateway that another thread owns (`SharedGateway::session_backend`) implements it by
//! sending each call to the owner. The session loop is the same code over both, so the frames, their order and the
//! sequence numbers are the same.

use super::methods::{Call, handle};
use crate::domain::{Error, MemberInfo, Principal, Result};
use crate::gateway::{Batch, Gateway, Subscription};
use crate::protocol::ServerFrame;
use crate::store::Store;
use std::sync::Arc;

/// How a look that may be cancelled ended (`Backend::handle_cancellable`, #1562).
#[derive(Debug)]
pub enum Outcome {
    /// The look ran to its end: the frames that answer it, complete.
    Done(Vec<ServerFrame>),
    /// The look was cancelled and gave no answer. Never a partial list standing in for a whole one.
    Cancelled,
}

/// Cancels the look in flight under one call id (#1562). It is `Send + Sync` so the thread that reads the input can
/// call it while the thread that made the look is blocked in the backend.
pub trait CancelHook: Send + Sync {
    /// Tell the look with `call_id` to stop. `true` only when such a look was in flight and this call told it to stop
    /// (a second cancel of the same look, a look that already finished and an unknown id are `false`). It never
    /// touches another look. An answer of `true` is not a promise about work already done: a look the backend had begun
    /// still ran to its own end and kept whatever audit it wrote; the caller just stops waiting for it.
    fn cancel(&self, call_id: &str) -> bool;
}

/// The hook of a backend that cannot interrupt a look: it reports, honestly, that nothing was cancelled (#485: a
/// default never claims a success it did not have).
pub struct NoCancel;

impl CancelHook for NoCancel {
    fn cancel(&self, _call_id: &str) -> bool {
        false
    }
}

/// The calls a session loop makes on a gateway. Every call names the principal it acts for.
pub trait Backend {
    /// The gateway's clock.
    fn now(&self) -> i64;
    /// The store's change token (see `Transport::change_token`).
    fn change_token(&self) -> Option<u64>;
    /// The newest sequence number of a room the principal may read.
    fn head(&self, who: &Principal, room: &str) -> Result<i64>;
    /// Move the principal's read cursor.
    fn ack(&self, who: &Principal, room: &str, seq: i64) -> Result<()>;
    /// One poll of a subscription (`Subscription::poll`).
    fn poll(&self, sub: &mut Subscription, who: &Principal, max: usize) -> Result<Batch>;
    /// Answer one plain request: the frames that answer it.
    fn handle(&self, who: &Principal, call: Call) -> Vec<ServerFrame>;
    /// `handle` for a connection whose edge verified a harness (#1096): a `join` is judged by it. `None` is the
    /// generic floor, which is what `handle` is.
    fn handle_as(
        &self,
        who: &Principal,
        call: Call,
        _harness: Option<&dyn crate::harness::Harness>,
    ) -> Vec<ServerFrame> {
        self.handle(who, call)
    }
    /// Whether a `join` of `room` asks the joiner's harness about `wake`, which takes a probe a server runs before it
    /// hands the join over (#2385). The default says no: nothing is probed, and an unmeasured harness meets no `wake`
    /// requirement.
    fn join_asks_wake(&self, _room: &str) -> bool {
        false
    }
    /// `handle_as` for a look that may be cancelled through `canceller()` under `call.id` (#1562). The default cannot be
    /// interrupted: it runs the call to its end and is never `Cancelled`, which agrees with the default `canceller`.
    fn handle_cancellable(
        &self,
        who: &Principal,
        call: Call,
        harness: Option<&dyn crate::harness::Harness>,
    ) -> Outcome {
        Outcome::Done(self.handle_as(who, call, harness))
    }
    /// The hook that cancels looks of `handle_cancellable`. The default is [`NoCancel`].
    fn canceller(&self) -> Arc<dyn CancelHook> {
        Arc::new(NoCancel)
    }
    /// After a post: how many messages from others wait unread when it was `who`'s first in `room` and nothing of the
    /// room was ever shown to it, else 0 (#1415; see `Gateway::first_post_unread`). Moves no cursor. The default says
    /// 0, which prints no notice, never a count it did not take.
    fn first_post_unread(&self, _who: &Principal, _room: &str) -> Result<usize> {
        Ok(0)
    }
    /// The members of a room the principal may read, for the notes on whom a post names (#3252). The default names none,
    /// which says nothing about anyone.
    fn members_seen(&self, _who: &Principal, _room: &str) -> Result<Option<Vec<MemberInfo>>> {
        Ok(None)
    }
    /// Whether the credential the principal proved still works, for a session that is idle (#2502): `Ok` while it does,
    /// else the refusal of rule `credential` (revoked, expired, or replaced by another). It renews nothing, so an idle
    /// session never keeps its own credential alive by being looked at. `Busy` is a store momentarily locked: it says
    /// neither, and the caller looks again. A principal that proved no credential is never refused. There is no default:
    /// a backend that forgot this would answer that every credential is still good (the #485 rule).
    fn check_credential(&self, who: &Principal) -> Result<()>;
    /// Prove a member from the text of its credential token: `Verified` when it is live, else the refusal. Nothing
    /// weaker is ever returned for a bad token.
    fn verify_credential(&self, member: &str, token: &str) -> Result<Principal>;
    /// Keep a `member-fixed` refusal the session made for the principal (#1084): a refusal row and a look at the breaker.
    fn note_member_fixed(&self, who: &Principal);
    /// Keep the server's counts-only note of forwarded identity headers it ignored (#1490): one audit row, text of
    /// header names and counts only (anything else is refused). Called by a timer, never per request. There is no
    /// default that keeps nothing: a backend that forgot to override this would have its rows read as kept (#1649, the
    /// #485 rule), so a backend with no audit says so by refusing.
    fn note_forwarded_ignored(&self, _counts: &str) -> Result<()> {
        Err(Error::Refused {
            rule: "no-audit".into(),
            reason: "this backend keeps no audit".into(),
        })
    }
}

impl<S: Store> Backend for Gateway<S> {
    fn now(&self) -> i64 {
        Gateway::now(self)
    }
    fn change_token(&self) -> Option<u64> {
        Gateway::change_token(self)
    }
    fn head(&self, who: &Principal, room: &str) -> Result<i64> {
        Gateway::head(self, who, room)
    }
    fn ack(&self, who: &Principal, room: &str, seq: i64) -> Result<()> {
        Gateway::ack(self, who, room, seq)
    }
    fn poll(&self, sub: &mut Subscription, who: &Principal, max: usize) -> Result<Batch> {
        sub.poll(self, who, max)
    }
    fn check_credential(&self, who: &Principal) -> Result<()> {
        Gateway::check_credential(self, who)
    }
    fn handle(&self, who: &Principal, call: Call) -> Vec<ServerFrame> {
        handle(self, who, call, None)
    }
    fn handle_as(
        &self,
        who: &Principal,
        call: Call,
        harness: Option<&dyn crate::harness::Harness>,
    ) -> Vec<ServerFrame> {
        handle(self, who, call, harness)
    }
    fn join_asks_wake(&self, room: &str) -> bool {
        // an unreadable requirement refuses the join whatever the harness says, so it asks nothing
        self.room_requirement(room)
            .ok()
            .flatten()
            .is_some_and(|req| req.caps.contains(&crate::harness::Capability::Wake))
    }
    fn first_post_unread(&self, who: &Principal, room: &str) -> Result<usize> {
        Gateway::first_post_unread(self, who, room)
    }
    fn members_seen(&self, who: &Principal, room: &str) -> Result<Option<Vec<MemberInfo>>> {
        Gateway::who(self, who, room).map(Some)
    }
    fn verify_credential(&self, member: &str, token: &str) -> Result<Principal> {
        let token =
            crate::keys::Token::parse(token).ok_or_else(|| crate::domain::Error::Refused {
                rule: "credential".into(),
                reason: "the credential is not valid".into(),
            })?;
        Gateway::verify_credential(self, member, &token)
    }
    fn note_member_fixed(&self, who: &Principal) {
        Gateway::note_member_fixed(self, who);
    }
    fn note_forwarded_ignored(&self, counts: &str) -> Result<()> {
        Gateway::note_forwarded_ignored(self, counts)
    }
}

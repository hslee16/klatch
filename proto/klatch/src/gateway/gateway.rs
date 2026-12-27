use crate::domain::{
    Claim, Error, MemberInfo, Message, PARKED_DEFAULT_SECS, Parked, Posted, Principal, Result,
    RoomDigest, parse_parked, shown, valid_name,
};
use crate::gateway::{Clock, Guard, Operation};
use crate::store::{ClaimRequest, HookEvent, NewMessage, Release, Seat, Seq, Store};

/// What a hook needs: unread messages and others' claims per room, and the rooms that were refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    pub rooms: Vec<RoomDigest>,
    pub refused: Vec<Refused>,
    pub now: i64,
}

/// A room the guard would not let the caller read, with the reason. Shown, never silently dropped (R19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub room: String,
    pub reason: String,
}

mod admin;
mod anchors;
mod ask_exit;
mod ask_refs;
mod ask_routing;
mod question_escalation;
use ask_routing::RoomAsks;
mod github_anchor;
pub use anchors::{AnchorAdapter, valid_anchor};
use github_anchor::{normalize_anchor, parse_events};
mod budget;
mod crossing;
mod delivery;
mod delivery_retry;
pub use delivery::DeliveryView;
pub use delivery_retry::WakePort;
mod dm;
mod dm_exchange;
mod facts_first;
mod lease;
mod pr_cap;
pub use lease::{
    DEFAULT_CAP_SECS, DEFAULT_EXTEND_SECS, DEFAULT_GRACE_SECS, LeaseAction, LeasePolicy,
    LeaseSource, Observed, lease_action,
};
mod grantor;
mod history;
pub use history::{History, HistoryRange};
mod find;
pub use find::{Found, find_window};
mod facilitator;
mod forwarded_note;
mod harness_shown;
mod integrator;
mod kind;
mod seat_shown;
mod shadow;
pub use harness_shown::HarnessRecords;
pub use shadow::{shadow_notice, unshadow};
mod librarian;
mod policy;
mod reviewer;
mod roles;
pub use roles::Role;
mod rate;
pub use rate::RateLimitEntry;
mod room_policy;
mod room_require;
mod room_settings;
mod rooms;
mod runs;
mod user_decision;
pub use rooms::invite_text;
pub use runs::{Archive, RunInfo, run_prefix, valid_run_id};
pub use user_decision::Decided;
mod scrub;
mod session_refusal;
mod ssh_key;
mod tripwire;
pub(crate) use tripwire::CANARY_KIND;
mod stats_scope;
pub use stats_scope::{STATS_FLOOR_DEFAULT_SECS, StatsCredentialInfo};
mod workers;
pub use workers::{
    CredentialInfo, CredentialSpec, DEFAULT_CREDENTIAL_MAX_LIFE_SECS, MAX_CREDENTIAL_TTL_SECS,
    check_credential,
};

mod board;
mod checks;
mod claims;
mod machine_checkpoint;
mod machine_status;
mod passive_claim;
mod presence;
mod priority;
mod reading;
use checks::{
    check_event_name, check_member, check_no_credentials, check_path, check_reason,
    check_release_path, check_room, check_session_id, check_status, identifier, invalid,
    plain_text,
};
mod specs;
pub use specs::{ClaimSpec, Handoff};

#[cfg(test)]
pub(crate) trait AsSpy {
    fn spy_calls(&self) -> usize;
    fn spy_fail(&self, fail: bool);
}

/// What a post is: the room, the body and the label asked for (`None` for the room's own).
pub type PostArgs<'a> = (&'a str, &'a str, Option<&'a str>);

pub struct Gateway<S: Store> {
    store: S,
    clock: Box<dyn Clock>,
    guard: Box<dyn Guard>,
    notifier: Box<dyn crate::gateway::Notifier>,
    /// Built for members (#507): an admin act needs the admin agent role. See `roles.rs`.
    for_members: bool,
    /// Where the lease rules learn whether a holder is alive (#304); none means claims keep only their TTL.
    leases: Option<Box<dyn LeaseSource>>,
    /// Where the harness shown by `who` and the board is read from (#1561), display only; none shows nothing.
    harness_records: Option<Box<dyn harness_shown::HarnessRecords>>,
    /// The minute's count of credential refusals (#2858, R9): how many kept a row and how many were left out.
    credential_refusals: std::cell::Cell<workers::RefusalWindow>,
    /// The last answer each stats credential was given (#3067), kept for the floor.
    stats_cache: stats_scope::StatsCache,
    /// The room-level policy rows of the pass running now, empty between commands (#2973). See `room_policy.rs`.
    held_room_policy: room_policy::HeldRows,
}

impl<S: Store> Gateway<S> {
    /// Panics when `store` does not declare every feature the gateway relies on (#485): a backend that skips one would
    /// otherwise lose it without any error. It is a defect of the backend, found the first time it is wired.
    pub fn new(store: S, clock: impl Clock + 'static, guard: impl Guard + 'static) -> Self {
        if let Err(e) = crate::store::require_features(&store) {
            panic!("{e}");
        }
        Self {
            store,
            clock: Box::new(clock),
            guard: Box::new(guard),
            notifier: Box::new(crate::gateway::NoNotifier),
            for_members: false,
            leases: None,
            harness_records: None,
            credential_refusals: Default::default(),
            stats_cache: Default::default(),
            held_room_policy: Default::default(),
        }
    }

    /// Mark this gateway as the one members act through (`klatch act`, `review`, `serve` and the hooks): an admin
    /// act is then refused to any member that does not hold the admin agent role. The terminal and launcher
    /// gateways (the human's) are not built this way.
    pub fn for_members(mut self) -> Self {
        self.for_members = true;
        self
    }

    /// Tell `notifier` about every post that is stored (#72). Replaces the default, which tells nobody.
    pub fn with_notifier(mut self, notifier: impl crate::gateway::Notifier + 'static) -> Self {
        self.notifier = Box::new(notifier);
        self
    }

    pub fn now(&self) -> i64 {
        self.clock.now()
    }

    /// The store, for a test in another module that has to stage what no public call can yet.
    #[cfg(test)]
    pub(crate) fn store_for_tests(&self) -> &S {
        &self.store
    }

    #[cfg(test)]
    pub(crate) fn store_calls(&self) -> usize
    where
        S: AsSpy,
    {
        self.store.spy_calls()
    }

    #[cfg(test)]
    pub(crate) fn set_store_failing(&self, fail: bool)
    where
        S: AsSpy,
    {
        self.store.spy_fail(fail)
    }

    /// Join as a caller that named no harness: the generic floor (CLI and instructions file), so a room that
    /// requires a capability the floor lacks refuses it. See `join_with_harness`.
    pub fn join(&self, who: &Principal, room: &str) -> Result<()> {
        self.join_with_harness(who, room, &crate::harness::Generic)
            .map(|_| ())
    }

    pub fn post(&self, who: &Principal, room: &str, body: &str) -> Result<Posted> {
        self.post_labeled(who, (room, body, None))
    }

    /// Post under a label: the room's own unless `label` says a lower one. `post` is `(room, body, label)`.
    pub fn post_labeled(&self, who: &Principal, post: PostArgs) -> Result<Posted> {
        self.post_and_route(who, post, None)
    }

    /// Post a message that carries a handoff: a kind and, optionally, an opaque payload for the next member. The
    /// payload is held to every rule the body is (credentials, canaries, private terms, the label of the room) and is
    /// sealed with the body under a sealed label.
    pub fn post_handoff(
        &self,
        who: &Principal,
        post: PostArgs,
        handoff: &Handoff,
    ) -> Result<Posted> {
        if handoff.kind == crate::domain::USER_DECISION_KIND {
            return Err(Error::Invalid(
                "that kind is written only by klatch's prompt hook".into(),
            ));
        }
        self.post_and_route(who, post, Some(handoff))
    }

    /// `post_with`, then the routing of the post when it is an ask.
    fn post_and_route(
        &self,
        who: &Principal,
        post: PostArgs,
        handoff: Option<&Handoff>,
    ) -> Result<Posted> {
        let (room, body) = (post.0, post.1);
        let posted = self.post_with(who, post, handoff)?;
        if crate::domain::is_ask(body) {
            self.route_ask_now(room, posted.seq);
        }
        Ok(posted)
    }

    /// Post an ask that declares a scope (#1171): the asker names the repository, bot area or project the ask is
    /// about, in the grammar of a member scope. `could_answer` then refuses a member whose own scope differs. The
    /// body must be an ask (`seeking:`) and the scope valid, both checked before anything is posted; every other rule
    /// is the one `post_labeled` meets. The scope is stored beside the ask and shown with it, never read from text.
    pub fn post_scoped(&self, who: &Principal, post: PostArgs, scope: &str) -> Result<Posted> {
        self.post_ask(who, post, Some(scope), &[])
    }

    /// Post an ask that may declare a scope (#1171) and carry refs to artifacts outside klatch (#1318). Everything is
    /// checked before anything is posted: the body is an ask, the scope is valid, every ref is well formed and within
    /// its caps (refused, never cut), carries no credential, passes the secret, canary and private-term rules the
    /// body does, and cannot launder a label (see `check_refs_label`). klatch never fetches or resolves a ref: they
    /// are stored beside the ask, as data, and shown with it, never read from the text.
    pub fn post_ask(
        &self,
        who: &Principal,
        post: PostArgs,
        scope: Option<&str>,
        refs: &[crate::domain::AskRef],
    ) -> Result<Posted> {
        check_member(who)?;
        check_ask_shape(post.1, scope, refs)?;
        let room = post.0;
        if !refs.is_empty() {
            check_room(room)?;
            self.check_refs_before_post(who, (room, post.1), refs)?;
        }
        // the label check on refs runs inside `post_with_refs`, after authorization and throttling: it judges a
        // message or room ref by the label of the room that holds it, and its answer must never reach a caller that is
        // stopped, throttled or cleared for nothing here (#1599)
        let posted = self.post_with_refs(who, post, None, refs)?;
        if let Some(scope) = scope {
            self.store.set_ask_scope(room, posted.seq, scope)?;
        }
        if !refs.is_empty() {
            self.store.set_ask_refs(room, posted.seq, refs)?;
        }
        // after the scope and refs are stored: they are part of what the routing reads (#1407)
        if crate::domain::is_ask(post.1) {
            self.route_ask_now(room, posted.seq);
        }
        Ok(posted)
    }

    fn post_with(
        &self,
        who: &Principal,
        post: PostArgs,
        handoff: Option<&Handoff>,
    ) -> Result<Posted> {
        self.post_with_refs(who, post, handoff, &[])
    }

    fn post_with_refs(
        &self,
        who: &Principal,
        (room, body, label): PostArgs,
        handoff: Option<&Handoff>,
        refs: &[crate::domain::AskRef],
    ) -> Result<Posted> {
        check_member(who)?;
        check_room(room)?;
        if let Some(h) = handoff {
            h.check()?;
        }
        if body.trim().is_empty() {
            return Err(Error::Invalid(
                "empty message: there is nothing to post".into(),
            ));
        }
        self.check_post_size(body)?;
        let op = Operation::Post {
            room: room.into(),
            body: body.into(),
        };
        let may_pause = || self.may_write(who, &op);
        self.refuse_text(who, (room, "post"), (body, &may_pause))?;
        if let Some(payload) = handoff.and_then(|h| h.payload) {
            self.refuse_text(who, (room, "post"), (payload, &may_pause))?;
        }
        self.authorize(who, &op)?;
        self.check_seat(who, (room, "post"))?;
        let created = self.check_creation(who, room)?;
        let label = self.post_label(who, room, label)?;
        self.check_budget(who, room, body)?;
        self.check_rate(who, room)?;
        if !refs.is_empty() {
            self.check_refs_label(who, (room, Some(&label)), refs)?;
        }
        let message = NewMessage::new((room, &who.member), who.attribution, &label, body);
        let message = match handoff {
            Some(Handoff {
                kind,
                payload: Some(p),
            }) => message.with_handoff(kind, p),
            Some(Handoff {
                kind,
                payload: None,
            }) => message.with_kind(kind),
            None => message,
        };
        let posted = self.write_noting_creation((who, room), created, || {
            self.store.post_as(&message, self.now())
        })?;
        self.notifier.posted(room, posted.seq, &who.member);
        self.ask_exits_after_post(room, (body, handoff.map(|h| h.kind)));
        self.park_by_post(who, body);
        if crate::domain::is_finished_line(body) {
            // the post is stored: a count that cannot be recorded never fails it
            let _ = self
                .store
                .record_claim_finished(room, &who.member, self.now());
        }
        self.store
            .clear_done(Seat::new(room, &who.member), self.now())?;
        Ok(posted)
    }

    /// The administrative rules (`klatch admin`, R11) and then the guard, before the store is touched: a member
    /// removed from a room, a paused gateway and a closed room each refuse with the rule that did.
    fn authorize(&self, who: &Principal, op: &Operation) -> Result<()> {
        self.authorize_quietly(who, op).inspect_err(|e| {
            self.note_refusal(who, (op.room().unwrap_or(""), op.name()), e);
        })
    }

    /// `authorize` without a refusal record, for the hook digest: it reports a room it cannot show on every run, and
    /// that is not an attempt by the member.
    fn authorize_quietly(&self, who: &Principal, op: &Operation) -> Result<()> {
        if let Some(room) = op.room() {
            self.check_stops(who, room, op)?;
            self.check_run(room)?;
            self.check_dm(who, room)?;
            if !matches!(op, Operation::Release { .. }) {
                self.check_clearance(who, room)?;
            }
        }
        self.check_guard(who, op)
    }

    /// Validate the caller and the room, then ask the guard. Runs before the store is touched.
    fn admit(&self, who: &Principal, room: &str, op: Operation) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        self.authorize(who, &op)
    }
}

/// The checks of an ask that declares a scope or refs, before anything is posted: the scope is valid, and a scope or
/// refs only go on a message that starts with `seeking:`.
fn check_ask_shape(body: &str, scope: Option<&str>, refs: &[crate::domain::AskRef]) -> Result<()> {
    if let Some(scope) = scope
        && !crate::domain::valid_scope(scope)
    {
        return Err(Error::Invalid(
            "bad scope: 1 to 80 characters of letters, digits and . : _ - /".into(),
        ));
    }
    // a question carries refs as an ask does (#2767), but no scope: a question is not routed by `could-answer`
    let is_ask = body.starts_with(crate::domain::ASK_PREFIX);
    let refs_ok = is_ask || crate::domain::is_question(body);
    if (scope.is_some() && !is_ask) || (!refs.is_empty() && !refs_ok) {
        return Err(Error::Invalid(
            "a scope can only go on an ask (a message that starts with `seeking:`), and refs only on an ask or a question (`question:`)".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

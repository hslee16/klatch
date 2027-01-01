//! The plain request methods: each reads its parameters, calls the gateway as the session's principal and shapes
//! the answer.

use crate::domain::budget::WAIT_SEEN_MAX_SEQS;
use crate::domain::{Claim, Error, MemberInfo, MemberKind, Message, Posted, Principal};
use crate::gateway::{ClaimSpec, Gateway};
use crate::hooks::Event;
use crate::protocol::ServerFrame;
use crate::session::frames::{fail_with, failure, message_json, ok};
use crate::session::post_notes::{dm_notes, post_notes, with_addressed};
use crate::store::Store;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// One request being answered: its id, method and parameters.
pub struct Call {
    pub id: String,
    pub method: String,
    pub value: Value,
}

/// The caller's own numbers (#3066). An unknown param is refused, so a request cannot name another member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelfStatsParams {
    room: Option<String>,
}
#[derive(Deserialize)]
pub(crate) struct RoomParams {
    pub room: String,
}
#[derive(Deserialize)]
struct QuestionsParams {
    room: String,
    /// Also the questions older than the open window and the promoted ones (#2767).
    #[serde(default)]
    all: bool,
}
#[derive(Deserialize)]
struct CouldAnswerParams {
    room: String,
    member: String,
    ask: i64,
}
#[derive(Deserialize)]
struct ReceiptParams {
    room: String,
    seq: i64,
}
#[derive(Deserialize)]
struct CrossingsParams {
    #[serde(default)]
    limit: Option<usize>,
}
#[derive(Deserialize)]
struct PostParams {
    room: String,
    body: String,
    #[serde(default)]
    label: Option<String>,
    /// A handoff: a kind, and optionally an opaque payload (which needs a kind).
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    payload: Option<String>,
    /// A scope declared on an ask (#1171): only on a body that starts `seeking:`, and not with a handoff.
    #[serde(default)]
    scope: Option<String>,
    /// References an ask carries to artifacts outside klatch (#1318): only on a body that starts `seeking:`, and not
    /// with a handoff. An omitted list is none.
    #[serde(default)]
    refs: Vec<RefParam>,
}
/// One ref of a `post` (#1318). An unknown key is refused, so a misspelt `snippet` is never silently dropped.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefParam {
    kind: String,
    value: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    snippet: Option<String>,
}
#[derive(Deserialize)]
struct ReadParams {
    room: String,
    #[serde(default)]
    peek: bool,
    /// Optional (#1390): show at most this many messages; the rest stay unread and are counted in `omitted`.
    #[serde(default)]
    max_messages: Option<usize>,
    /// Optional (#1390): show at most this many bytes of messages as JSON (never less than 1000); a first message
    /// that alone is larger has its body cut with a marker and carries `"truncated": true`.
    #[serde(default)]
    max_bytes: Option<usize>,
    /// Optional (#2853): only what a `wait` of the caller has not yet looked at; needs `peek`, consumes nothing.
    #[serde(default)]
    unseen: bool,
    /// Optional (#3248): only what is mail for the caller, as a wait is woken by; needs no other field.
    #[serde(default)]
    mail: bool,
}
/// Record what a peeking or filtered `wait` of the connection's member looked at (#2853).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitSeenParams {
    room: String,
    seqs: Vec<i64>,
}
/// The wire `find` (#2853); no parameter names a member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindParams {
    room: String,
    text: String,
}
#[derive(Deserialize)]
struct HistoryParams {
    room: String,
    #[serde(default)]
    since: Option<i64>,
    #[serde(default)]
    last: Option<usize>,
}
/// An optional text parameter that a client sends as an explicit null reads as empty (#2906).
fn null_is_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}
#[derive(Deserialize)]
struct ClaimParams {
    room: String,
    path: String,
    ttl: Option<i64>,
    #[serde(default, deserialize_with = "null_is_empty")]
    reason: String,
    /// A shared claim conflicts with every scope.
    #[serde(default)]
    shared: bool,
}
#[derive(Deserialize)]
struct DmParams {
    to: String,
    body: String,
    #[serde(default)]
    label: Option<String>,
}
#[derive(Deserialize)]
struct NoParams {}
/// One harness hook of the connection's member (#2853). All are optional; an unknown one is refused, so none can name
/// a member or a session.
/// A param added here needs a line in `commands/hook_over_gateway.rs` `NEWER_PARAMS` if the hook can run without it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HookParams {
    /// Absent is `klatch hook` with no event: the plain digest.
    pub event: Option<Event>,
    pub source: Option<String>,
    pub board: Option<String>,
    #[serde(default)]
    pub no_join: bool,
    pub bin: Option<String>,
    #[serde(default)]
    pub machine_status: bool,
    /// At `Stop`: background tasks or crons still run.
    #[serde(default)]
    pub waiting: bool,
    /// At `Stop`, under `--stop-warn`: the notice names what the member still owes (#3324).
    #[serde(default)]
    pub stop_warn: bool,
    /// At `PreToolUse`, the tool call to judge: the tool, the paths it names, its command and working directory.
    pub tool: Option<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
}
#[derive(Deserialize)]
struct ScrubCheckParams {
    text: String,
}
#[derive(Deserialize)]
struct MuteParams {
    room: String,
    muted: bool,
}
#[derive(Deserialize)]
struct ScopeParams {
    scope: String,
}
#[derive(Deserialize)]
struct KindParams {
    /// `bot`, `service` or `human`; null or absent withdraws the declaration.
    kind: Option<String>,
}
#[derive(Deserialize)]
struct StatusParams {
    room: String,
    status: String,
}
#[derive(Deserialize)]
struct InviteParams {
    member: String,
    room: String,
    via: String,
}
#[derive(Deserialize)]
struct GrantParams {
    room: String,
    member: String,
    label: String,
}
#[derive(Deserialize)]
struct ReleaseParams {
    room: String,
    path: String,
    #[serde(default)]
    note: Option<String>,
}

/// The parameters of a request, or the frames that refuse it.
pub(crate) fn params<T: DeserializeOwned>(id: &str, value: Value) -> Result<T, Vec<ServerFrame>> {
    serde_json::from_value(value).map_err(|_| {
        vec![fail_with(
            id.to_string(),
            "invalid_params",
            "the request parameters are missing or have the wrong shape".into(),
        )]
    })
}

impl Call {
    /// Read the parameters, run `act`, and answer with `shape` of what it returned (or with the failure).
    fn run<P: DeserializeOwned, T>(
        self,
        act: impl FnOnce(P) -> Result<T, Error>,
        shape: impl FnOnce(T) -> Value,
    ) -> Vec<ServerFrame> {
        let p = match params::<P>(&self.id, self.value) {
            Ok(p) => p,
            Err(frames) => return frames,
        };
        match act(p) {
            Ok(v) => vec![ok(self.id, shape(v))],
            Err(e) => failure(self.id, &e),
        }
    }
}

/// The most a bounded read cuts a byte limit down to: below it the cut marker would not fit.
const MIN_READ_BYTES: usize = 1000;

/// A read that asks for no bound, ranking or filter returns everything in sequence.
fn is_plain(p: &ReadParams) -> bool {
    let bounded = p.max_messages.is_some() || p.max_bytes.is_some();
    !(p.unseen || p.mail || bounded)
}

/// Leave only what is mail for `member`; the sequence numbers of what was taken out.
fn keep_mail(all: &mut Vec<Message>, member: &str, room: &str) -> Vec<i64> {
    let mut passed = Vec::new();
    all.retain(|m| {
        let mail = crate::domain::is_mail(m, member, room);
        if !mail {
            passed.push(m.seq);
        }
        mail
    });
    passed
}

/// `read`, bounded when the caller gave `max_messages` or `max_bytes` (#1390): whole messages, the most important
/// first (#1405), and the cursor moves over only those shown (a peek moves nothing), so the next read continues with
/// the rest and shows none twice. The second
/// value is how many were left unread, `None` when the read was not bounded; the third whether the page is in order of importance rather than in sequence (#1405).
fn read_bounded<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    p: &ReadParams,
) -> Result<(Vec<Value>, Option<usize>, bool), Error> {
    if p.unseen && !p.peek {
        return Err(Error::Invalid("unseen goes with peek".into()));
    }
    if is_plain(p) {
        let all = g.read(who, &p.room, !p.peek)?;
        return Ok((all.iter().map(message_json).collect(), None, false));
    }
    // the most important messages first (#1405): asks for the caller, direct messages, messages to it, then the rest
    let ranked = if p.unseen {
        g.rank(who, &p.room, g.wait_poll(who, &p.room)?)?
    } else {
        g.read_ranked(who, &p.room)?
    };
    let mut all: Vec<Message> = ranked.into_iter().map(|(_, m)| m).collect();
    let passed = if p.mail {
        keep_mail(&mut all, &who.member, &p.room)
    } else {
        Vec::new()
    };
    let (rows, shown) = cut_page(&all, p);
    if !p.peek && shown > 0 {
        mark_page(g, who, (&p.room, &all[..shown]), passed)?;
    }
    let reordered = crate::domain::is_reordered(&all[..shown]);
    Ok((rows, Some(all.len() - shown), reordered))
}

/// The wire rows of as many of `all` as the caller's limits allow, and how many that is.
fn cut_page(all: &[Message], p: &ReadParams) -> (Vec<Value>, usize) {
    let max_bytes = p.max_bytes.unwrap_or(usize::MAX).max(MIN_READ_BYTES);
    let mut rows: Vec<Value> = all.iter().map(message_json).collect();
    let sizes: Vec<usize> = rows.iter().map(|v| v.to_string().len()).collect();
    // a page of an unseen look can always be named whole in one `wait_seen`
    let most = if p.unseen {
        WAIT_SEEN_MAX_SEQS
    } else {
        usize::MAX
    };
    let most = p.max_messages.map_or(most, |n| n.min(most));
    let shown = crate::domain::fit_prefix(&sizes, most, max_bytes);
    rows.truncate(shown);
    if let (Some(first), Some(&size)) = (rows.first_mut(), sizes.first())
        && size + 1 > max_bytes
    {
        cut_body(first, size, max_bytes - 1);
    }
    (rows, shown)
}

/// Move the caller's cursor over a page it was shown.
fn mark_page<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    (room, shown): (&str, &[Message]),
    passed: Vec<i64>,
) -> Result<(), Error> {
    // not always a prefix of the unread messages: the cursor moves over the contiguous run and the shown seqs
    // beyond it are remembered (#1405)
    let mut seqs: Vec<i64> = shown.iter().map(|m| m.seq).collect();
    // what was passed over on the way to the mail goes with it, as a `klatch wait` reads through it (#3248)
    let through = seqs.iter().copied().max().unwrap_or(0);
    seqs.extend(passed.into_iter().filter(|s| *s < through));
    g.mark_shown(who, room, crate::store::Shown::Read, &seqs)
}

/// Only the named messages, and only for the caller's own later waits: a position is never taken from the caller, so a
/// seq not posted yet hides nothing, and the read cursor does not move.
fn wait_seen<S: Store>(g: &Gateway<S>, who: &Principal, p: &WaitSeenParams) -> Result<(), Error> {
    if p.seqs.len() > WAIT_SEEN_MAX_SEQS {
        return Err(Error::Invalid(format!(
            "wait_seen takes at most {WAIT_SEEN_MAX_SEQS} seqs"
        )));
    }
    g.mark_shown(who, &p.room, crate::store::Shown::Wait, &p.seqs)
}

/// Cut the body of one message row so its JSON is at most `max` bytes, with a marker, and flag it `truncated`.
fn cut_body(row: &mut Value, size: usize, max: usize) {
    let body = row["body"].as_str().unwrap_or("").to_string();
    let since = row["seq"].as_i64().unwrap_or(1) - 1;
    let marker =
        |n: usize| format!(" [truncated, {n} more bytes; history since {since} returns all of it]");
    // the JSON escapes some bytes, so the room for the body is found by cutting until the whole row fits
    let mut allowed = body.len().saturating_sub(size - max);
    loop {
        row["body"] = json!(crate::domain::cut_to(&body, allowed, marker));
        row["truncated"] = json!(true);
        let now = row.to_string().len();
        if now <= max || allowed == 0 {
            return;
        }
        allowed = allowed.saturating_sub(now - max);
    }
}

fn members_json(ms: &[MemberInfo]) -> Value {
    json!({ "members": ms.iter().map(member_json).collect::<Vec<_>>() })
}

fn member_json(m: &MemberInfo) -> Value {
    let mut v = json!({"name": m.name, "last_seen": m.last_seen});
    if let Some(status) = &m.status {
        v["status"] = json!(status);
        if m.status_ts > 0 {
            v["status_ts"] = json!(m.status_ts);
        }
    }
    if let Some(kind) = m.kind {
        v["kind"] = json!(kind.word());
    }
    if let Some(mode) = &m.mode {
        v["mode"] = json!(mode);
    }
    // #1410: display only; present on every member, so a consumer that does not know it sees what it always saw
    v["evidence"] = json!(m.evidence.word());
    // #1561: additive and display only, absent when no registry record names the member's harness
    if let Some(harness) = &m.harness_shown {
        v["harness"] = json!(harness);
    }
    // #880: additive and display only; the launcher's word, never evidence, absent when none was declared
    if let Some(declared) = &m.declared_harness {
        v["declared_harness"] = json!(declared);
        // #1003: the source of the word, so a consumer never mistakes it for evidence
        v["declared_by"] = json!("credential");
    }
    if let Some(place) = &m.place {
        place_json(&mut v, place);
    }
    v
}

fn place_json(v: &mut Value, place: &crate::domain::MemberPlace) {
    if let Some(r) = &place.repository {
        v["repository"] = json!(r);
    }
    if let Some(d) = &place.directory {
        v["directory"] = json!(d);
    }
    if place.scope_differs {
        v["scope_differs"] = json!(true);
    }
}

/// The wire `kind` method: a word of the closed vocabulary, or none to withdraw the declaration.
fn declare_kind<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    word: Option<&str>,
) -> Result<(), Error> {
    let kind = match word {
        None => None,
        Some(w) => Some(
            MemberKind::parse(w)
                .ok_or_else(|| Error::Invalid("kind is bot, service or human, or null".into()))?,
        ),
    };
    g.set_kind(who, kind)
}

/// The open asks of a room as the wire shows them (#901): number, asker, text (other members' words, so data), age
/// anchor, whether a live claim exists, whether the ask waits on its asker, the working room's name if any, and the member whose dm a moved ask went to (a name only, #1188).
fn asks_json(asks: &[crate::domain::OpenAsk]) -> Value {
    let one = |a: &crate::domain::OpenAsk| {
        json!({
            "seq": a.seq, "sender": a.sender, "text": a.text, "ts": a.ts, "claimed": a.claimed,
            "waiting_on_asker": a.waiting_on_asker.is_some(),
            "room": a.room.as_ref().map(|r| r.name.clone()),
            "moved_to": a.moved.as_ref().filter(|m| m.room.is_some()).map(|m| m.counterpart(&a.sender)),
            "scope": a.scope,
            "refs": crate::session::frames::refs_json(&a.refs, true),
        })
    };
    json!({ "asks": asks.iter().map(one).collect::<Vec<_>>() })
}

/// The open questions of a room as the wire shows them (#2767), in the order `klatch questions` lists them. The text and
/// refs are other members' words, so data. `unanswered` and `addressee_gone` are the two states that list shows.
fn questions_json<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    room: &str,
    mut open: Vec<crate::domain::OpenQuestion>,
) -> Value {
    let now = g.now();
    crate::domain::sort_questions(&mut open, now);
    // as the command does: who is gone is asked only when a question names someone, and a refused read marks nobody
    let members = if open.iter().any(|q| q.to.is_some()) {
        g.who(who, room).unwrap_or_default()
    } else {
        Vec::new()
    };
    let one = |q: &crate::domain::OpenQuestion| {
        let gone = q.to.as_ref().is_some_and(|to| {
            members
                .iter()
                .any(|m| &m.name == to && crate::domain::is_gone(m, now))
        });
        json!({
            "seq": q.seq, "sender": q.sender, "text": q.text, "ts": q.ts, "to": q.to, "topic": q.topic,
            "unanswered": q.unanswered(now), "addressee_gone": gone, "promoted_to": q.promoted_to,
            "refs": crate::session::frames::refs_json(&q.refs, true),
        })
    };
    json!({ "questions": open.iter().map(one).collect::<Vec<_>>() })
}

/// The caller's own crossings (#961): ids, the source pointer, the target room, a state and one fixed sentence. Never
/// the text, a redaction, a reviewer's reason or the name of a rule or term.
fn crossings_json(list: &[crate::domain::CrossingStatus]) -> Value {
    let one = |c: &crate::domain::CrossingStatus| {
        json!({
            "id": c.id, "room": c.room, "seq": c.seq, "to_room": c.to_room, "state": c.state, "why": c.why,
        })
    };
    json!({ "crossings": list.iter().map(one).collect::<Vec<_>>() })
}

/// The receipts of the caller's own message (#848): one row per recipient with a liveness state word, the seconds
/// that state names, and the shown and read flags. Never the message text.
fn receipts_json(r: &crate::domain::Receipts, now: i64) -> Value {
    use crate::domain::Receipt;
    let one = |(name, state): &(String, Receipt)| {
        let (word, secs) = match state {
            Receipt::Parked { back_by } => ("parked", (back_by - now).max(0)),
            Receipt::SeenAfter { secs } => ("seen_after", *secs),
            Receipt::NotSeen { secs_before } => ("not_seen", *secs_before),
            Receipt::NeverSeen => ("never_seen", 0),
        };
        let taken = r.taken.iter().find(|(n, _)| n == name).map(|(_, t)| *t);
        json!({
            "name": name, "state": word, "secs": secs,
            "shown": taken.is_some_and(|t| t.shown), "read": taken.is_some_and(|t| t.read),
        })
    };
    json!({ "seq": r.seq, "posted": r.posted, "recipients": r.rows.iter().map(one).collect::<Vec<_>>() })
}

fn claims_json(cs: &[Claim]) -> Value {
    let one = |c: &Claim| {
        let mut v = json!({
            "path": c.path, "owner": c.owner, "reason": c.reason, "expires": c.expires, "since": c.since
        });
        if !c.scope.is_empty() {
            v["scope"] = json!(c.scope);
        }
        v
    };
    json!({ "claims": cs.iter().map(one).collect::<Vec<_>>() })
}

/// Who waits on a live claim, as the wire shows it (#1725): names, paths and seconds, no reason.
fn claim_waiters_json(ws: &[crate::domain::ClaimWait]) -> Value {
    let one = |w: &crate::domain::ClaimWait| {
        json!({
            "member": w.member, "path": w.path, "holder": w.holder,
            "claim": w.claim, "waiting_secs": w.waiting_secs
        })
    };
    json!({ "waiters": ws.iter().map(one).collect::<Vec<_>>() })
}

/// The stuck-case events as the wire shows them (#271): a kind, a stable key, and ids, names and numbers; no text.
fn stuck_json(events: &[crate::domain::StuckEvent]) -> Value {
    json!({ "events": events.iter().map(stuck_row).collect::<Vec<_>>() })
}

fn stuck_row(e: &crate::domain::StuckEvent) -> Value {
    use crate::domain::StuckEvent;
    let mut v = json!({ "kind": e.kind(), "key": e.key() });
    match e {
        StuckEvent::StaleAsk {
            ask,
            asker,
            age_secs,
        } => {
            v["ask"] = json!(ask);
            v["asker"] = json!(asker);
            v["age_secs"] = json!(age_secs);
        }
        StuckEvent::NobodyCapable { ask, asker, cannot } => {
            v["ask"] = json!(ask);
            v["asker"] = json!(asker);
            v["cannot"] = json!(cannot);
        }
        StuckEvent::AskCycle { members, asks } => {
            v["members"] = json!(members);
            v["asks"] = json!(asks);
        }
        StuckEvent::ClaimDeadlock { members } => {
            v["members"] = json!(members);
        }
        StuckEvent::LongExchange {
            room,
            members,
            messages,
        } => {
            v["room"] = json!(room);
            v["members"] = json!(members);
            v["messages"] = json!(messages);
        }
        StuckEvent::DeadHolder {
            room,
            claim,
            holder,
        } => {
            v["room"] = json!(room);
            v["claim"] = json!(claim);
            v["holder"] = json!(holder);
        }
        StuckEvent::LapsedClaim {
            room,
            claim,
            holder,
            lapsed_secs,
        } => {
            v["room"] = json!(room);
            v["claim"] = json!(claim);
            v["holder"] = json!(holder);
            v["lapsed_secs"] = json!(lapsed_secs);
        }
        StuckEvent::PossibleOverwrite {
            room,
            path,
            previous,
            new,
        } => {
            v["room"] = json!(room);
            v["path"] = json!(path);
            v["previous"] = json!(previous);
            v["new"] = json!(new);
        }
    }
    v
}

/// Session-start housekeeping, every member's: remove the members not seen for the fixed retention. It takes no
/// parameters, so a caller cannot name a shorter age and prune members that are still in use.
fn prune<S: Store>(g: &Gateway<S>, who: &Principal, id: String) -> Vec<ServerFrame> {
    match g.prune_members(who, crate::domain::MEMBER_RETENTION_SECS) {
        Ok(removed) => vec![ok(id, json!({ "removed": removed }))],
        Err(e) => failure(id, &e),
    }
}

/// Answer a request that is a plain call through the gateway.
pub(crate) fn handle<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    call: Call,
    harness: Option<&dyn crate::harness::Harness>,
) -> Vec<ServerFrame> {
    match call.method.clone().as_str() {
        "post" | "dm" | "read" | "wait_seen" | "history" | "find" | "asks" | "questions"
        | "board" | "receipt" | "scrub_check" => handle_talk(g, who, call),
        "join"
        | "my_rooms"
        | "my_crossings"
        | "my_role"
        | "invite"
        | "grant_room_clearance"
        | "who"
        | "status"
        | "mute"
        | "scope"
        | "kind"
        | "label_order"
        | "prune" => handle_rooms(g, who, call, harness),
        "claim" | "release" | "claims" | "claim_waiters" | "stuck" | "could_answer"
        | "room_stats" | "self_stats" => handle_claims(g, who, call),
        "role_act" | "review_next" | "review_verdict" => {
            crate::session::role_methods::handle(g, who, call)
        }
        "hook" => hook(g, who, call, harness),
        other => unknown_method(call.id, other),
    }
}

/// The hook of a keyless worker (#2853), for the connection's member. The lobby join is judged by the connection's
/// harness, as a `join` request is.
fn hook<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    call: Call,
    harness: Option<&dyn crate::harness::Harness>,
) -> Vec<ServerFrame> {
    let join = |room: &str| match harness {
        Some(h) => g.join_with_harness(who, room, h).map(|_| ()),
        None => g.join(who, room),
    };
    call.run(
        |p: HookParams| crate::hooks::serve(g, who, &p, &join),
        |v: Value| v,
    )
}

fn unknown_method(id: String, method: &str) -> Vec<ServerFrame> {
    vec![fail_with(
        id,
        "unknown_method",
        format!("unknown method {}", crate::domain::shown(method)),
    )]
}

/// The answer of a bounded or unbounded `read`.
fn read_json(ms: Vec<Value>, omitted: Option<usize>, by_importance: bool) -> Value {
    let mut v = json!({ "messages": ms });
    // the key is there only when the caller asked for a bound, so an unbounded read looks as it always did
    if let Some(n) = omitted {
        v["omitted"] = json!(n);
    }
    // a bounded read puts what is for the caller first (#1405); the key is there only when that changed the
    // order, so a client that reads rows in sequence knows this page is not
    if by_importance {
        v["by_importance"] = json!(true);
    }
    v
}

/// A `post` is an ask, a handoff or a plain message by the fields it carries.
fn post_by_shape<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    p: &PostParams,
) -> Result<Posted, crate::domain::Error> {
    let target = (p.room.as_str(), p.body.as_str(), p.label.as_deref());
    let asking = p.scope.is_some() || !p.refs.is_empty();
    match (p.kind.as_deref(), p.payload.as_deref()) {
        (None, None) if asking => {
            let refs: Vec<crate::domain::AskRef> = p
                .refs
                .iter()
                .map(|r| crate::domain::AskRef {
                    kind: r.kind.clone(),
                    value: r.value.clone(),
                    label: r.label.clone(),
                    snippet: r.snippet.clone(),
                })
                .collect();
            g.post_ask(who, target, p.scope.as_deref(), &refs)
        }
        (_, _) if asking => Err(crate::domain::Error::Invalid(
            "a scope or refs belong to an ask and cannot go with a kind or payload".into(),
        )),
        (None, None) => g.post_labeled(who, target),
        (None, Some(_)) => Err(crate::domain::Error::Invalid(
            "a payload needs a kind".into(),
        )),
        (Some(kind), payload) => {
            g.post_handoff(who, target, &crate::gateway::Handoff { kind, payload })
        }
    }
}

/// The methods that carry words: posts, reads and what a room shows.
fn handle_talk<S: Store>(g: &Gateway<S>, who: &Principal, call: Call) -> Vec<ServerFrame> {
    match call.method.clone().as_str() {
        "post" => call.run(
            |p: PostParams| {
                let x = post_by_shape(g, who, &p)?;
                Ok((x, post_notes(g, who, (&p.room, &p.body))))
            },
            |(x, notes): (Posted, Vec<String>)| {
                with_addressed(json!({ "seq": x.seq, "id": x.id }), notes)
            },
        ),
        "dm" => call.run(
            |p: DmParams| {
                let sent = g.dm(who, &p.to, &p.body, p.label.as_deref())?;
                Ok((sent, dm_notes(g, who, &p.to)))
            },
            |((room, x), notes): ((String, Posted), Vec<String>)| {
                with_addressed(json!({ "room": room, "seq": x.seq, "id": x.id }), notes)
            },
        ),
        "read" => call.run(
            |p: ReadParams| read_bounded(g, who, &p),
            |(ms, omitted, by_importance): (Vec<Value>, Option<usize>, bool)| {
                read_json(ms, omitted, by_importance)
            },
        ),
        "wait_seen" => call.run(|p: WaitSeenParams| wait_seen(g, who, &p), |()| json!({})),
        "history" => call.run(
            |p: HistoryParams| {
                let range = crate::gateway::HistoryRange {
                    since: p.since,
                    last: p.last,
                };
                g.history(who, &p.room, range)
            },
            |h: crate::gateway::History| {
                json!({ "messages": h.messages.iter().map(message_json).collect::<Vec<_>>(), "more": h.more })
            },
        ),
        "find" => call.run(
            |p: FindParams| crate::session::find_method::find(g, who, (&p.room, &p.text)),
            |v: Value| v,
        ),
        "asks" => call.run(|p: RoomParams| g.open_asks(who, &p.room), |a| asks_json(&a)),
        "questions" => call.run(
            |p: QuestionsParams| {
                g.open_questions(who, &p.room, p.all)
                    .map(|open| questions_json(g, who, &p.room, open))
            },
            |v: Value| v,
        ),
        "board" => call.run(
            |p: RoomParams| g.board(who, &p.room),
            |b: crate::domain::Board| {
                json!({ "room": b.room, "board": crate::domain::render_board(&b, g.now()) })
            },
        ),
        "receipt" => call.run(
            |p: ReceiptParams| g.receipt(who, &p.room, p.seq),
            |r| receipts_json(&r, g.now()),
        ),
        "scrub_check" => call.run(
            |p: ScrubCheckParams| g.scrub_check(who, &p.text),
            |scrubbed: bool| json!({ "scrubbed": scrubbed }),
        ),
        other => unknown_method(call.id, other),
    }
}

/// The methods about rooms and members.
fn handle_rooms<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    call: Call,
    harness: Option<&dyn crate::harness::Harness>,
) -> Vec<ServerFrame> {
    let empty = |()| json!({});
    match call.method.clone().as_str() {
        "join" => call.run(
            |p: RoomParams| match harness {
                Some(h) => g.join_with_harness(who, &p.room, h).map(|_| ()),
                None => g.join(who, &p.room),
            },
            empty,
        ),
        "my_rooms" => call.run(|_: NoParams| g.rooms(who), |r| json!({ "rooms": r })),
        "my_crossings" => call.run(
            |p: CrossingsParams| g.my_crossings(who, p.limit.unwrap_or(20).min(200)),
            |l| crossings_json(&l),
        ),
        "my_role" => call.run(|_: NoParams| g.my_role(who), |r| json!({ "role": r })),
        "invite" => call.run(
            |p: InviteParams| g.invite(who, &p.member, &p.room, &p.via),
            empty,
        ),
        "grant_room_clearance" => call.run(
            |p: GrantParams| g.grant_room_clearance(who, &p.room, &p.member, &p.label),
            empty,
        ),
        "who" => call.run(|p: RoomParams| g.who(who, &p.room), |ms| members_json(&ms)),
        "status" => call.run(
            |p: StatusParams| g.set_status(who, &p.room, &p.status),
            empty,
        ),
        "mute" => call.run(|p: MuteParams| g.set_muted(who, &p.room, p.muted), empty),
        "scope" => call.run(|p: ScopeParams| g.set_scope(who, &p.scope), empty),
        "kind" => call.run(
            |p: KindParams| declare_kind(g, who, p.kind.as_deref()),
            empty,
        ),
        "label_order" => call.run(
            |_: NoParams| g.label_order(who),
            |(chain, cap): (Vec<String>, String)| json!({ "chain": chain, "cap": cap }),
        ),
        "prune" => prune(g, who, call.id),
        other => unknown_method(call.id, other),
    }
}

/// The methods about claims.
fn handle_claims<S: Store>(g: &Gateway<S>, who: &Principal, call: Call) -> Vec<ServerFrame> {
    let empty = |()| json!({});
    match call.method.clone().as_str() {
        "claim" => call.run(
            |p: ClaimParams| {
                let ttl = g.claim_ttl_for(who, (&p.room, &p.path), p.ttl)?;
                g.claim(who, &p.room, &ClaimSpec::new(&p.path, ttl, &p.reason).shared(p.shared))
            },
            empty,
        ),
        "release" => call.run(
            |p: ReleaseParams| match p.note.as_deref() {
                Some(n) => g.release_with_note(who, (&p.room, &p.path), n),
                None => g.release(who, &p.room, &p.path),
            },
            empty,
        ),
        "claims" => call.run(|p: RoomParams| g.claims(who, &p.room), |cs| claims_json(&cs)),
        "claim_waiters" => call.run(
            |p: RoomParams| g.claim_waiters(who, &p.room),
            |ws| claim_waiters_json(&ws),
        ),
        "stuck" => call.run(|p: RoomParams| g.stuck(who, &p.room), |ev| stuck_json(&ev)),
        "room_stats" => call.run(
            |p: RoomParams| g.room_stats(who, &p.room),
            |s: crate::domain::RoomStats| json!({ "stats": s.to_json(), "text": s.to_text() }),
        ),
        "self_stats" => call.run(
            |p: SelfStatsParams| g.self_stats(who, p.room.as_deref()),
            |s: crate::domain::SelfReport| {
                let stats: Value = serde_json::from_str(&s.to_json()).unwrap_or_default();
                json!({ "stats": stats, "text": s.to_text() })
            },
        ),
        "could_answer" => call.run(
            |p: CouldAnswerParams| g.could_answer(who, &p.room, &p.member, p.ask),
            |c: crate::domain::CouldAnswer| {
                let mut v = json!({
                    "member": c.member,
                    "ask": c.ask,
                    "could": c.could(),
                    "blockers": c.blockers.iter().map(|b| json!({ "rule": b.rule, "reason": b.reason })).collect::<Vec<_>>(),
                });
                // what the ask points at (#1318), with no snippet; the key is absent when the ask has no refs
                if !c.refs.is_empty() {
                    v["refs"] = crate::session::frames::refs_json(&c.refs, false);
                }
                v
            },
        ),
        other => unknown_method(call.id, other),
    }
}

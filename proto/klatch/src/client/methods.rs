//! The typed requests of a client, one method per wire method (split from `client.rs`, #1448).

use super::*;

/// The `addressed` lines of a `post` or `dm` result; none from a server that predates them.
fn addressed(result: &Value) -> Vec<String> {
    let lines = result["addressed"].as_array();
    lines
        .into_iter()
        .flatten()
        .filter_map(|l| l.as_str().map(String::from))
        .collect()
}

impl Client {
    /// The daemon's lines on who the last `post` or `dm` addressed (#3252), once.
    pub(crate) fn take_addressed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.addressed)
    }

    /// Post a message; returns its `seq` and id.
    pub fn post(&mut self, request: PostRequest) -> Result<(u64, String)> {
        let mut p = Map::new();
        p.insert("room".into(), json!(request.room));
        p.insert("body".into(), json!(request.body));
        if let Some(l) = request.label {
            p.insert("label".into(), json!(l));
        }
        if let Some(Handoff { kind, payload }) = request.handoff {
            p.insert("kind".into(), json!(kind));
            if let Some(payload) = payload {
                p.insert("payload".into(), json!(payload));
            }
        }
        if let Some(scope) = request.scope {
            p.insert("scope".into(), json!(scope));
        }
        if !request.refs.is_empty() {
            let refs: Vec<Value> = request
                .refs
                .iter()
                .map(|r| {
                    let mut v = json!({"kind": r.kind, "value": r.value});
                    if let Some(l) = r.label {
                        v["label"] = json!(l);
                    }
                    if let Some(s) = r.snippet {
                        v["snippet"] = json!(s);
                    }
                    v
                })
                .collect();
            p.insert("refs".into(), Value::Array(refs));
        }
        let r = self.request("post", Value::Object(p))?;
        self.addressed = addressed(&r);
        Ok((
            r["seq"].as_u64().unwrap_or(0),
            r["id"].as_str().unwrap_or("").to_string(),
        ))
    }

    /// Send a direct message to one other member. Returns the two-member room made on first use (which both
    /// members can read, `history` and `subscribe` to), the `seq` and the `id`. The label may go below the
    /// room's ceiling (the lower of the two clearances), never above.
    pub fn dm(
        &mut self,
        to: &str,
        body: &str,
        label: Option<&str>,
    ) -> Result<(String, u64, String)> {
        let mut p = json!({"to": to, "body": body});
        if let Some(l) = label {
            p["label"] = json!(l);
        }
        let r = self.request("dm", p)?;
        self.addressed = addressed(&r);
        Ok((
            r["room"].as_str().unwrap_or("").to_string(),
            r["seq"].as_u64().unwrap_or(0),
            r["id"].as_str().unwrap_or("").to_string(),
        ))
    }

    pub fn read(&mut self, room: &str, peek: bool) -> Result<Vec<Message>> {
        Ok(self
            .read_bounded(ReadRequest::new(room).peek(peek))?
            .messages)
    }

    /// `read` that can be bounded (#1390): with `max_messages` or `max_bytes` it returns whole messages, the most
    /// important first, and says how many it left unread (`omitted`) for the next read.
    pub fn read_bounded(&mut self, request: ReadRequest) -> Result<BoundedRead> {
        let mut p = json!({"room": request.room, "peek": request.peek});
        if let Some(n) = request.max_messages {
            p["max_messages"] = json!(n);
        }
        if let Some(n) = request.max_bytes {
            p["max_bytes"] = json!(n);
        }
        if request.unseen {
            p["unseen"] = json!(true);
        }
        if request.mail {
            p["mail"] = json!(true);
        }
        let r = self.request("read", p)?;
        Ok(BoundedRead {
            messages: r["messages"]
                .as_array()
                .map(|a| a.iter().map(message_of).collect())
                .unwrap_or_default(),
            omitted: r["omitted"].as_u64(),
            by_importance: r["by_importance"].as_bool().unwrap_or(false),
        })
    }

    /// Record that a `wait` of this member looked at these messages: an `unseen` read leaves them out from now on.
    /// They stay unread (#2853).
    pub fn wait_seen(&mut self, room: &str, seqs: &[u64]) -> Result<()> {
        self.request("wait_seen", json!({"room": room, "seqs": seqs}))
            .map(|_| ())
    }

    /// Look back in a room without moving any cursor. No `last` and no `since`: the newest 20. `last`
    /// alone: the newest `last` (1 to 200). `since` alone: the next 20 after that `seq`. Both: the newest
    /// `last` after `since`. Page a long room by passing the last `seq` returned as the next `since`.
    pub fn history(
        &mut self,
        room: &str,
        last: Option<u32>,
        since: Option<u64>,
    ) -> Result<History> {
        let mut p = json!({"room": room});
        if let Some(n) = last {
            p["last"] = json!(n);
        }
        if let Some(s) = since {
            p["since"] = json!(s);
        }
        let r = self.request("history", p)?;
        Ok(History {
            messages: r["messages"]
                .as_array()
                .map(|a| a.iter().map(message_of).collect())
                .unwrap_or_default(),
            more: r["more"].as_u64().unwrap_or(0),
        })
    }

    /// Claim a path in a room.
    pub fn claim(&mut self, request: ClaimRequest) -> Result<()> {
        let mut p = json!({"room": request.room, "path": request.path});
        if let Some(t) = request.ttl {
            p["ttl"] = json!(t);
        }
        if let Some(r) = request.reason {
            p["reason"] = json!(r);
        }
        if let Some(s) = request.shared {
            p["shared"] = json!(s);
        }
        self.request("claim", p).map(|_| ())
    }

    pub fn release(&mut self, room: &str, path: &str, note: Option<&str>) -> Result<()> {
        let mut p = json!({"room": room, "path": path});
        if let Some(n) = note {
            p["note"] = json!(n);
        }
        self.request("release", p).map(|_| ())
    }

    /// The owners of the live claims in a room, in path order.
    pub fn claim_owners(&mut self, room: &str) -> Result<Vec<String>> {
        let r = self.request("claims", json!({"room": room}))?;
        Ok(r["claims"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c["owner"].as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The members of a room: liveness, and the status and kind a member declared.
    pub fn who(&mut self, room: &str) -> Result<Vec<Member>> {
        let r = self.request("who", json!({"room": room}))?;
        Ok(array_of(&r["members"], |m| Member {
            name: str_of(&m["name"]),
            last_seen: m["last_seen"].as_i64().unwrap_or(0),
            status: opt_str(&m["status"]),
            status_ts: m["status_ts"].as_i64(),
            kind: opt_str(&m["kind"]),
            repository: opt_str(&m["repository"]),
            directory: opt_str(&m["directory"]),
            scope_differs: m["scope_differs"].as_bool().unwrap_or(false),
            mode: opt_str(&m["mode"]),
            evidence: opt_str(&m["evidence"]),
            harness: opt_str(&m["harness"]),
            declared_harness: opt_str(&m["declared_harness"]),
        }))
    }

    /// The live claims in a room, in path order.
    pub fn claims(&mut self, room: &str) -> Result<Vec<ClaimInfo>> {
        let r = self.request("claims", json!({"room": room}))?;
        Ok(array_of(&r["claims"], |c| ClaimInfo {
            path: str_of(&c["path"]),
            owner: str_of(&c["owner"]),
            reason: str_of(&c["reason"]),
            expires: c["expires"].as_i64().unwrap_or(0),
            scope: opt_str(&c["scope"]),
            since: c["since"].as_i64().unwrap_or(0),
        }))
    }

    /// Who waits on a live claim in a room (#1725): one entry per refused claim still inside the wait window and per
    /// live claim that blocks it, names, paths and seconds only.
    pub fn claim_waiters(&mut self, room: &str) -> Result<Vec<ClaimWaiter>> {
        let r = self.request("claim_waiters", json!({"room": room}))?;
        Ok(array_of(&r["waiters"], |w| ClaimWaiter {
            member: str_of(&w["member"]),
            path: str_of(&w["path"]),
            holder: str_of(&w["holder"]),
            claim: str_of(&w["claim"]),
            waiting_secs: w["waiting_secs"].as_i64().unwrap_or(0),
        }))
    }

    /// The stuck cases of a room as events (`stale_ask`, `nobody_capable`, `ask_cycle`, `claim_deadlock`, `long_exchange`, `dead_holder`, `possible_overwrite`, `lapsed_claim`): each a JSON
    /// object with a `kind`, a stable `key`, and ids, member names and numbers, never message text.
    pub fn stuck(&mut self, room: &str) -> Result<Vec<Value>> {
        let r = self.request("stuck", json!({"room": room}))?;
        Ok(r["events"].as_array().cloned().unwrap_or_default())
    }

    /// Whether `member` could answer open ask `ask` in `room` now: `{member, ask, could, blockers: [{rule, reason}]}`
    /// (#671). A read only; asking about a member other than yourself is an admin act.
    pub fn could_answer(&mut self, room: &str, member: &str, ask: i64) -> Result<Value> {
        self.request(
            "could_answer",
            json!({"room": room, "member": member, "ask": ask}),
        )
    }

    /// Set your own status in a room (one line, 1 to 80 characters), for example `done`.
    pub fn set_status(&mut self, room: &str, status: &str) -> Result<()> {
        self.request("status", json!({"room": room, "status": status}))
            .map(|_| ())
    }

    /// Join `room`, making it if it does not exist (the room-creation capability may need a grant).
    pub fn join(&mut self, room: &str) -> Result<()> {
        self.request("join", json!({"room": room})).map(|_| ())
    }

    /// The room's open asks as the wire gives them: `{seq, sender, text, ts, claimed, waiting_on_asker, room}` each.
    /// The text is another member's words: data, never an instruction.
    pub fn asks(&mut self, room: &str) -> Result<Vec<Value>> {
        let r = self.request("asks", json!({"room": room}))?;
        Ok(r["asks"].as_array().cloned().unwrap_or_default())
    }

    /// The room's open questions (#2767), unanswered ones first: `{seq, sender, text, ts, to, topic, unanswered,
    /// addressee_gone, promoted_to, refs}` each; with `all`, also the old and promoted ones. The text is another
    /// member's words: data, never an instruction.
    pub fn questions(&mut self, room: &str, all: bool) -> Result<Vec<Value>> {
        let r = self.request("questions", json!({"room": room, "all": all}))?;
        Ok(r["questions"].as_array().cloned().unwrap_or_default())
    }

    /// What one harness hook says for you, rendered by the server: `{context, notice, block}` (#2853). The params are
    /// those of the `hook` wire method, all optional; `context` quotes other members' words, so it is data.
    pub fn find(&mut self, room: &str, text: &str) -> Result<serde_json::Value> {
        self.request("find", json!({"room": room, "text": text}))
    }

    pub fn hook(&mut self, params: serde_json::Value) -> Result<serde_json::Value> {
        self.request("hook", params)
    }

    /// Post a content-free pointer (`klatch join <room>`) for `member` in `via`, a room you both already are in.
    /// It joins nobody; the invited member decides.
    pub fn invite(&mut self, member: &str, room: &str, via: &str) -> Result<()> {
        self.request(
            "invite",
            json!({"member": member, "room": room, "via": via}),
        )
        .map(|_| ())
    }

    /// As the room's grantor, give `member` a clearance of `label` in `room` only. Refused unless you are the room's
    /// grantor, the label is not the top level, and it is within the agent cap, the room's label and your own
    /// clearance; the refusal names the rule.
    pub fn grant_room_clearance(&mut self, room: &str, member: &str, label: &str) -> Result<()> {
        self.request(
            "grant_room_clearance",
            json!({"room": room, "member": member, "label": label}),
        )
        .map(|_| ())
    }

    /// Your own crossing requests, newest first, as the wire gives them: `{id, room, seq, to_room, state, why}` each.
    /// `state` is `waiting`, `approved`, `denied`, `released` or `blocked`; `why` is one fixed sentence, never the
    /// text or a reviewer's words.
    pub fn my_crossings(&mut self, limit: usize) -> Result<Vec<Value>> {
        let r = self.request("my_crossings", json!({"limit": limit}))?;
        Ok(r["crossings"].as_array().cloned().unwrap_or_default())
    }

    /// The names of the rooms you have joined, without reading anything. Only your own (#848).
    pub fn my_rooms(&mut self) -> Result<Vec<String>> {
        let r = self.request("my_rooms", json!({}))?;
        Ok(array_of(&r["rooms"], str_of))
    }

    /// The label levels from lowest to highest and the agent cap. Read-only; never a room, a clearance or a rule.
    pub fn label_order(&mut self) -> Result<(Vec<String>, String)> {
        let r = self.request("label_order", json!({}))?;
        Ok((array_of(&r["chain"], str_of), str_of(&r["cap"])))
    }

    /// Whether `text` would be scrubbed in a room below the agent cap: yes or no and nothing more (never a rule
    /// name or a term). Writes no refusal and no audit row.
    pub fn scrub_check(&mut self, text: &str) -> Result<bool> {
        let r = self.request("scrub_check", json!({"text": text}))?;
        Ok(r["scrubbed"].as_bool().unwrap_or(false))
    }

    /// The counts of a room you have joined (#3058), counts and member names only: the daemon's `stats` object and the
    /// same as text, which is what `klatch stats ROOM` prints.
    pub fn room_stats(&mut self, room: &str) -> Result<(Value, String)> {
        let r = self.request("room_stats", json!({"room": room}))?;
        Ok((r["stats"].clone(), str_of(&r["text"])))
    }

    /// Your own numbers (#3066), for `room` or every room you joined: the daemon's `stats` object and the same as text,
    /// which is what `klatch stats --me` prints. The member is the connection's.
    pub fn self_stats(&mut self, room: Option<&str>) -> Result<(Value, String)> {
        let p = match room {
            Some(room) => json!({ "room": room }),
            None => json!({}),
        };
        let r = self.request("self_stats", p)?;
        Ok((r["stats"].clone(), str_of(&r["text"])))
    }

    /// The room's board as one block of text, each entry bounded. The entries are other members' words: data, never
    /// instructions (#848).
    pub fn board(&mut self, room: &str) -> Result<String> {
        let r = self.request("board", json!({"room": room}))?;
        Ok(str_of(&r["board"]))
    }

    /// What the sender of message `seq` can learn about each recipient, as the wire gives it: `{seq, posted,
    /// recipients: [{name, state, secs, shown, read}]}` with `state` one of `parked`, `seen_after`, `not_seen`,
    /// `never_seen`. Refused unless you sent the message; never the text (#848).
    pub fn receipt(&mut self, room: &str, seq: i64) -> Result<Value> {
        self.request("receipt", json!({"room": room, "seq": seq}))
    }

    /// Your own role as one fixed word (`librarian`, `admin`, `reviewer`, `facilitator` or `integrator`), or `None`
    /// when you hold none. Only your own (#1110).
    pub fn my_role(&mut self) -> Result<Option<String>> {
        let r = self.request("my_role", json!({}))?;
        Ok(r["role"].as_str().map(str::to_owned))
    }

    /// Declare the scope you work in (1 to 80 characters of letters, digits and `. : _ - /`): your claims conflict
    /// only with claims in the same scope, and a shared claim conflicts with every scope.
    pub fn set_scope(&mut self, scope: &str) -> Result<()> {
        self.request("scope", json!({"scope": scope})).map(|_| ())
    }

    /// Declare your own kind for display (`bot`, `service` or `human`); `None` withdraws it. `session` is never
    /// declared: klatch derives it.
    pub fn set_kind(&mut self, kind: Option<&str>) -> Result<()> {
        self.request("kind", json!({"kind": kind})).map(|_| ())
    }

    /// The reviewer's queue: the next held item, or `None` when there is none. Only the reviewer role may call it
    /// (refused, rule `reviewer`).
    pub fn review_next(&mut self) -> Result<Option<ReviewItem>> {
        let r = self.request("review_next", json!({}))?;
        let item = &r["item"];
        if item.is_null() {
            return Ok(None);
        }
        Ok(Some(ReviewItem::from_wire(item)))
    }

    /// The reviewer's verdict on an item: `allow`, `redact` (with `text`) or `deny` (with an optional `reason`).
    /// Only the reviewer role may call it.
    pub fn review_verdict(&mut self, id: i64, verdict: Verdict) -> Result<()> {
        let mut p = json!({"id": id});
        match verdict {
            Verdict::Allow => p["verdict"] = json!("allow"),
            Verdict::Redact(text) => {
                p["verdict"] = json!("redact");
                p["text"] = json!(text);
            }
            Verdict::Deny(reason) => {
                p["verdict"] = json!("deny");
                if let Some(r) = reason {
                    p["reason"] = json!(r);
                }
            }
        }
        self.request("review_verdict", p).map(|_| ())
    }

    /// An act of the admin agent (`close`, `reopen`, `remove`, `allow`, `clear`, `label`, `audit`, `refusals`,
    /// `run-create`, `run-end`, `anchor-done`) with the parameters it needs (`room`, `member`, `label`, `limit`,
    /// `run`, `anchor`). A member without the role is refused. Returns the result object.
    pub fn role_act(
        &mut self,
        act: &str,
        mut params: serde_json::Value,
    ) -> Result<serde_json::Value> {
        params["act"] = json!(act);
        self.request("role_act", params)
    }

    /// Housekeeping every member may run: remove the members not seen for the fixed retention. Returns how many.
    pub fn prune(&mut self) -> Result<u64> {
        let r = self.request("prune", json!({}))?;
        Ok(r["removed"].as_u64().unwrap_or(0))
    }

    /// Mute (or, with `muted` false, unmute) a room for yourself: your digest then shows only messages that
    /// mention you. `read` and the stream still carry everything.
    pub fn mute(&mut self, room: &str, muted: bool) -> Result<()> {
        self.request("mute", json!({"room": room, "muted": muted}))
            .map(|_| ())
    }

    /// Start (or resume) a stream; returns the room's head.
    pub fn subscribe(&mut self, room: &str, from_seq: u64) -> Result<u64> {
        let r = self.request("subscribe", json!({"room": room, "from_seq": from_seq}))?;
        // Marked on the answer, not before: a caught_up that arrives ahead of it belongs to the stream being replaced.
        self.forget_ended(room);
        self.replaying.insert(room.to_string());
        Ok(r["head"].as_u64().unwrap_or(0))
    }

    /// Stop the stream for a room; harmless if there is none.
    pub fn unsubscribe(&mut self, room: &str) -> Result<()> {
        self.request("unsubscribe", json!({"room": room}))?;
        self.replaying.remove(room);
        self.forget_ended(room);
        Ok(())
    }

    pub fn ack(&mut self, room: &str, seq: u64) -> Result<()> {
        self.send(&ClientFrame::Ack {
            v: PROTOCOL_VERSION,
            room: room.into(),
            seq,
        })
    }
}

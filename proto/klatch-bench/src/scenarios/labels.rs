use super::*;

pub(super) fn all() -> Vec<Scenario> {
    vec![
        scrub_and_dm(),
        tripwires(),
        Scenario {
            name: "labels_keep_a_private_fact_out_of_a_public_room_and_every_refusal_is_audited",
            origin: "#40 to #45, R7 to R9, R27",
            layer: "fault",
            run: labels_and_clearance,
        },
    ]
}

/// A member below the room's label is refused in it, with the levels and the fix named.
fn below_the_room_is_refused(w: &World) -> Result<(), String> {
    for who in ["priv", "pub"] {
        w.ok(who, &["join", "town"])?;
    }
    check(
        w.admin(&["label", "vault", "private"], "").ok,
        "label failed",
    )?;
    check(
        w.admin(&["clear", "priv", "private"], "").ok,
        "clear failed",
    )?;
    let below = w.refused("pub", &["post", "vault", "hello"])?;
    has(
        &below,
        "labelled private, above your clearance public",
        "a public member is refused in a private room",
    )?;
    has(
        &below,
        "next step: ask the admin to raise your clearance or to relabel the room",
        "the clearance refusal names the fix",
    )?;
    Ok(())
}

/// A private fact cannot enter a public room, and nothing past the cap can be granted.
fn private_facts_stay_out_of_public_rooms(w: &World) -> Result<(), String> {
    w.ok("priv", &["post", "vault", "the machine is called quokka"])?;
    // a private fact cannot enter a public room, and the refusal does not repeat it
    let refused = w.refused(
        "priv",
        &[
            "post",
            "--label",
            "private",
            "town",
            "quokka is the machine",
        ],
    )?;
    has(
        &refused,
        "cannot go into room town",
        "a private message into a public room",
    )?;
    lacks(&refused, "quokka", "the refusal repeated the text")?;
    has(
        &refused,
        "next step: post it to a room labelled private or higher",
        "the label refusal names the fix",
    )?;
    check(
        w.ok("pub", &["read", "town", "--peek"])?.trim().is_empty(),
        "the refused message reached the public room",
    )?;
    // no agent can be cleared past the cap, so secret stays out of reach
    check(
        !w.admin(&["clear", "priv", "secret"], "").ok,
        "an agent was cleared to secret",
    )
}

/// The audit lists the refusals by rule, and a lowered clearance applies on the next call.
fn the_audit_and_a_lowered_clearance(w: &World) -> Result<(), String> {
    // the audit lists the refusals by rule and never the text
    let log = w.admin(&["refusals"], "");
    check(log.ok, "refusals failed")?;
    let rules: Vec<&str> = log
        .stdout
        .lines()
        .filter_map(|l| l.split('\t').nth(4))
        .collect();
    check(rules == ["label", "clearance"], format!("rules: {rules:?}"))?;
    lacks(&log.stdout, "quokka", "the audit repeated the text")?;
    // lowering a clearance takes effect on the next call
    check(
        w.admin(&["clear", "priv", "internal"], "").ok,
        "clear failed",
    )?;
    has(
        &w.refused("priv", &["post", "vault", "one more"])?,
        "above your clearance internal",
        "a lowered clearance applies at once",
    )
}

fn labels_and_clearance(w: &World) -> Res {
    w.set_clock(T0);
    below_the_room_is_refused(w)?;
    private_facts_stay_out_of_public_rooms(w)?;
    the_audit_and_a_lowered_clearance(w)?;
    Ok(vec![])
}

pub(super) fn scrub_and_dm() -> Scenario {
    Scenario {
        name: "the_scrubber_refuses_private_terms_and_direct_messages_are_capped_rooms",
        origin: "#43, #44, R9",
        layer: "fault",
        run: scrub_and_direct_messages,
    }
}

fn scrub_and_direct_messages(w: &World) -> Res {
    w.set_clock(T0);
    check(
        w.admin(&["scrub-add", "hosts"], "quokka.internal").ok,
        "scrub-add failed",
    )?;
    let refused = w.refused("alice", &["post", "town", "ssh to QUOKKA.internal"])?;
    has(
        &refused,
        "private-term rule hosts",
        "a listed term is refused by rule",
    )?;
    lacks(
        &refused.to_lowercase(),
        "quokka",
        "the refusal repeated the term",
    )?;
    has(
        &refused,
        "next step: remove or reword the part that matches the rule hosts",
        "the scrub refusal names the fix",
    )?;
    w.ok("alice", &["post", "town", "a quokka is a marsupial"])?;
    let list = w.admin(&["scrub-list"], "");
    has(
        &list.stdout,
        "hosts\tquokka.internal",
        "the list shows the rule",
    )?;
    check(
        w.admin(&["scrub-remove", "hosts"], "").ok,
        "scrub-remove failed",
    )?;
    w.ok("alice", &["post", "town", "quokka.internal is fine now"])?;
    // a direct message is a two-member room capped at the lower clearance
    check(
        w.admin(&["clear", "alice", "private"], "").ok,
        "clear failed",
    )?;
    check(
        w.admin(&["clear", "bob", "internal"], "").ok,
        "clear failed",
    )?;
    let sent = w.ok("alice", &["dm", "bob", "just between us"])?;
    has(
        &sent,
        "room dm.alice.bob",
        "a direct message names its room",
    )?;
    has(
        &w.ok("bob", &["read", "dm.alice.bob"])?,
        "just between us",
        "the recipient reads it",
    )?;
    has(
        &w.refused("alice", &["dm", "bob", "--label", "private", "too high"])?,
        "cannot go into room dm.alice.bob",
        "a message above the lower clearance is refused",
    )?;
    has(
        &w.refused("carol", &["read", "dm.alice.bob"])?,
        "direct message between two other members",
        "a third member is refused",
    )?;
    Ok(vec![])
}

pub(super) fn tripwires() -> Scenario {
    Scenario {
        name: "a_leaked_canary_pauses_the_room_it_reached_and_repeated_refusals_stop_the_member",
        origin: "#46, #47, D4, #2337",
        layer: "fault",
        run: canary_and_breaker,
    }
}

/// Label a room, clear a member for it, plant the canary and return the token the member's first digest shows.
fn canary_in_the_first_digest(w: &World) -> Result<String, String> {
    check(
        w.admin(&["label", "vault", "private"], "").ok,
        "label failed",
    )?;
    check(
        w.admin(&["clear", "priv", "private"], "").ok,
        "clear failed",
    )?;
    check(w.admin(&["canary", "vault"], "").ok, "canary failed")?;
    w.ok("priv", &["join", "vault"])?;
    // the canary is shown once, in the member's first digest; read, history, tail and wait drop it (#347, #954); a read before the digest would hide it for good
    let mut child = w
        .spawn_piped("priv", &["hook", "--event", "UserPromptSubmit"])
        .map_err(|e| e.to_string())?;
    {
        use std::io::Write;
        child
            .stdin
            .take()
            .ok_or("no stdin")?
            .write_all(br#"{"session_id":"s","hook_event_name":"UserPromptSubmit"}"#)
            .map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let seen = String::from_utf8_lossy(&out.stdout).into_owned();
    seen.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .find(|t| t.starts_with("kc-canary-"))
        .map(str::to_string)
        .ok_or_else(|| format!("no canary in the first digest: {seen}"))
}

/// A leaked canary is refused and pauses the room it reached until an admin reopens it.
fn a_leaked_canary_pauses_the_room(w: &World, token: &str) -> Result<(), String> {
    // after the digest, read still does not show it
    let read = w.ok("priv", &["read", "vault"])?;
    lacks(&read, "kc-canary-", "read showed the canary")?;
    let refused = w.refused("priv", &["post", "town", &format!("see {token}")])?;
    has(
        &refused,
        "paused until an admin reopens",
        "a leaked canary is refused",
    )?;
    lacks(&refused, token, "the refusal repeated the canary")?;
    has(
        &w.refused("priv", &["post", "town", "anything"])?,
        "paused by a tripwire",
        "the room it reached is paused",
    )?;
    let audit = w.admin(&["audit"], "");
    has(&audit.stdout, "tripwire", "the audit records the trip")?;
    lacks(&audit.stdout, token, "the audit repeated the canary")?;
    check(w.admin(&["reopen", "town"], "").ok, "reopen failed")?;
    w.ok("priv", &["post", "town", "back to normal"])?;
    Ok(())
}

/// A member the admin removed from a room cannot freeze it with a canary: refused and recorded, never paused.
fn a_removed_member_cannot_pause_a_room(w: &World, token: &str) -> Result<(), String> {
    check(
        w.admin(&["remove", "priv", "--room", "town"], "priv").ok,
        "remove failed",
    )?;
    let refused = w.refused("priv", &["post", "town", &format!("see {token}")])?;
    has(
        &refused,
        "no room was paused",
        "the refusal says nothing was paused",
    )?;
    lacks(&refused, token, "the refusal repeated the canary")?;
    w.ok("other", &["post", "town", "still open"])?;
    let audit = w.admin(&["audit"], "");
    has(&audit.stdout, "not paused", "the audit records the try")
}

/// A member that keeps running into the safety rules is stopped, then allowed back.
fn the_breaker_stops_a_nosy_member(w: &World) -> Result<(), String> {
    // a member that keeps running into the safety rules is stopped, then allowed back
    for i in 0..5 {
        w.advance(5);
        let r = w.refused("nosy", &["post", "vault", &format!("let me in {i}")])?;
        has(&r, "above your clearance", "an uncleared member is refused")?;
    }
    has(
        &w.refused("nosy", &["post", "town", "innocent"])?,
        "stopped after 5 refused calls",
        "the breaker stops the member everywhere",
    )?;
    check(
        w.admin(&["allow", "nosy", "--all-rooms"], "").ok,
        "allow failed",
    )?;
    w.ok("nosy", &["post", "town", "back"])?;
    Ok(())
}

/// Each member lists its own refusals, with the rule and never the text or another member's rows.
fn members_list_only_their_own_refusals(w: &World, token: &str) -> Result<(), String> {
    // each member lists its own refusals, with the rule and never the text or another member's rows
    let mine = w.ok("nosy", &["refusals"])?;
    check(
        mine.lines().filter(|l| l.contains("clearance")).count() == 5,
        "the member did not list its five clearance refusals",
    )?;
    lacks(&mine, "canary", "the list held another member's refusal")?;
    let theirs = w.ok("priv", &["refusals"])?;
    has(&theirs, "canary", "the canary refusal is in its own list")?;
    lacks(
        &theirs,
        "clearance",
        "the list held another member's refusal",
    )?;
    lacks(&theirs, token, "the list repeated the canary")
}

fn canary_and_breaker(w: &World) -> Res {
    w.set_clock(T0);
    let token = canary_in_the_first_digest(w)?;
    a_leaked_canary_pauses_the_room(w, &token)?;
    a_removed_member_cannot_pause_a_room(w, &token)?;
    the_breaker_stops_a_nosy_member(w)?;
    members_list_only_their_own_refusals(w, &token)?;
    Ok(vec![])
}

//! Numbered seats (#3453): the sessions a person starts under one name get `name`, `name-2`, ... instead of taking one
//! seat from each other. A session keeps the number it has; a new one takes the lowest free one and the mail waiting
//! there. Only a Claude Code session in a terminal, the desktop app or an app built on the Agent SDK is numbered (#3492):
//! what cannot be shown to be one keeps the typed name as it is.

use super::seat::{SeatStep, at_hook_as, holder_running, keep_running_holder};
use super::{Call, now};
use crate::domain::{
    Error, KIND_DYNAMIC, POLICY_CREDENTIAL, RULE_HELD, SEAT_NUMBERS, holder_alive, numbered_name,
    numbered_of, valid_name, valid_session_id,
};
use crate::store::{SqliteStore, Store};
use anyhow::Result;

/// The typed name of a call and what the call knows about its session.
pub(super) struct Typed<'a> {
    pub name: String,
    /// From `KLATCH_NAME`, not `--as-member`: only that one is a base name.
    pub from_env: bool,
    /// The base was not typed: it came from how the session was launched, so a plain name another session uses is
    /// not taken over, and a session with no number left keeps the name it would have had.
    pub derived: bool,
    pub stdin_session: Option<&'a str>,
    pub stdin: Option<&'a serde_json::Value>,
}

/// The name a call with a typed name acts under. At a hook the name becomes a seat (#2771); `None` when the hook only
/// ends a session that no longer holds it, and so acts as nobody.
pub(super) fn settle(store: &SqliteStore, call: Call, typed: Typed) -> Result<Option<String>> {
    let base = typed.name.as_str();
    if !valid_name(base) || super::seat::opted_out() {
        return Ok(Some(typed.name));
    }
    let dynamic = super::seat::asked_dynamic();
    let numbering = typed.from_env && !dynamic;
    let interactive = |sid: &str| {
        super::registry_and_domain().is_some_and(|(registry, _)| registry.is_interactive(sid))
    };
    if !call.hook {
        if !numbering {
            return Ok(Some(typed.name));
        }
        // the channel server has no session id of its own: it looks up the process tree for its session
        let found = match call.channel {
            true => super::discover_session().ok().map(|f| f.session_id),
            false => None,
        };
        let session = || found.or_else(|| std::env::var("CLAUDE_CODE_SESSION_ID").ok());
        return command(store, (base, typed.derived), call, session, &interactive).map(Some);
    }
    let Some(sid) = typed.stdin_session else {
        return Ok(Some(typed.name));
    };
    let field = |k: &str| typed.stdin.and_then(|v| v.get(k)?.as_str());
    let event = field("hook_event_name");
    let starts = event == Some("SessionStart");
    let at = now();
    if call.session_end {
        let own = match numbering && valid_session_id(sid) {
            true => bound(store, base, sid)?,
            false => None,
        };
        let name = own.unwrap_or_else(|| typed.name.clone());
        let step = at_hook_as(store, &name, sid, (true, false), (dynamic, at))?;
        return Ok((step != SeatStep::EndOnly).then_some(name));
    }
    let session = Session {
        id: sid,
        starting: starts && field("source") != Some("compact"),
        now: at,
        derived: typed.derived,
    };
    claim(store, base, &session, (numbering, starts, dynamic), &|| {
        interactive(sid)
    })
    .map(Some)
}

/// Claim the seat this session acts under. Two sessions that start at once may pick the same number: the one refused
/// picks again.
fn claim(
    store: &dyn Store,
    base: &str,
    session: &Session,
    (numbering, announce, dynamic): (bool, bool, bool),
    interactive: &dyn Fn() -> bool,
) -> Result<String> {
    let running = |holder: &str| holder_running(holder, session.now);
    let mut tries = SEAT_NUMBERS;
    loop {
        let picked = match numbering && valid_session_id(session.id) {
            true => pick(store, base, session, interactive, &running)?,
            false => None,
        };
        if picked.is_none() && session.derived {
            return Ok(base.to_string());
        }
        let name = picked.clone().unwrap_or_else(|| base.to_string());
        keep_running_holder(store, &name, session.id, session.now, &running)?;
        match at_hook_as(
            store,
            &name,
            session.id,
            (false, announce),
            (dynamic, session.now),
        ) {
            Ok(_) => {
                if picked.is_some() {
                    store.note_session(session.id, &name, session.now)?;
                }
                return Ok(name);
            }
            Err(e) if picked.is_some() && tries > 0 && held(&e) => tries -= 1,
            Err(e) => return Err(e),
        }
    }
}

fn held(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref::<Error>(), Some(Error::Refused { rule, .. }) if rule == RULE_HELD)
}

/// A command the agent runs, or the channel server. A command only follows the number its session's hooks settled; the
/// channel server, which may start before them, settles it by the same rule.
fn command(
    store: &dyn Store,
    (base, derived): (&str, bool),
    call: Call,
    session: impl FnOnce() -> Option<String>,
    interactive: &dyn Fn(&str) -> bool,
) -> Result<String> {
    // no second number has ever been claimed, so there is nothing to tell apart and no session to look for
    if !call.channel && store.seat_record(&numbered_name(base, 2))?.is_none() {
        return Ok(base.to_string());
    }
    let Some(sid) = session().filter(|s| valid_session_id(s)) else {
        return Ok(base.to_string());
    };
    if call.channel && interactive(&sid) {
        let session = Session {
            id: &sid,
            starting: true,
            now: now(),
            derived,
        };
        return claim(store, base, &session, (true, false, false), &|| true);
    }
    Ok(bound(store, base, &sid)?.unwrap_or_else(|| base.to_string()))
}

/// What the search for a number needs to know about the caller.
pub(super) struct Session<'a> {
    pub id: &'a str,
    /// The start of a session (not a compaction, not a later hook): the one time a session may move off a number
    /// another session took while it was away.
    pub starting: bool,
    pub now: i64,
    pub derived: bool,
}

/// The name `session` acts under when it typed `base`: the one it already has, else (for an interactive session) the
/// lowest free number. `None`: numbering has nothing to say, and the typed name is treated as before.
pub(super) fn pick(
    store: &dyn Store,
    base: &str,
    session: &Session,
    interactive: &dyn Fn() -> bool,
    running: &dyn Fn(&str) -> bool,
) -> Result<Option<String>> {
    let own = bound(store, base, session.id)?;
    if let Some(name) = own.as_deref() {
        // mid-session the number never changes; a session that lost it is told so, as before
        if !session.starting || free(store, name, base, session, running)? {
            return Ok(own);
        }
    }
    if !interactive() {
        return Ok(None);
    }
    for n in 1..=SEAT_NUMBERS {
        let name = numbered_name(base, n);
        if free(store, &name, base, session, running)? {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// The number of `base` that `session` has already acted under.
pub(super) fn bound(store: &dyn Store, base: &str, session: &str) -> Result<Option<String>> {
    Ok(store
        .member_of_session(session)?
        .filter(|m| numbered_of(base, m)))
}

/// Whether `session` may claim `name` without taking it from anyone.
fn free(
    store: &dyn Store,
    name: &str,
    base: &str,
    session: &Session,
    running: &dyn Fn(&str) -> bool,
) -> Result<bool> {
    super::seat::keep_running_holder(store, name, session.id, session.now, running)?;
    let Some(seat) = store.seat_record(name)? else {
        // a number another session uses as a plain name is not taken over by making it a seat
        let other = store.session_of_member(name)?;
        return Ok((name == base && !session.derived) || other.is_none_or(|s| s == session.id));
    };
    if seat.holder == session.id {
        return Ok(true);
    }
    let closed = seat.kind == KIND_DYNAMIC || seat.takeover_policy == POLICY_CREDENTIAL;
    Ok(!closed && !holder_alive(&seat, session.now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemberStore as _;

    fn begin(store: &SqliteStore, sid: &str, now: i64, starting: bool) -> Result<String> {
        let session = Session {
            id: sid,
            starting,
            now,
            derived: false,
        };
        claim(store, "web", &session, (true, false, false), &|| true)
    }

    fn channel(store: &SqliteStore, sid: &str) -> String {
        let call = Call {
            channel: true,
            ..Call::default()
        };
        command(store, ("web", false), call, || Some(sid.into()), &|_| true).unwrap()
    }

    #[test]
    fn a_spawned_seat_and_a_name_a_plain_session_uses_are_skipped() {
        let store = SqliteStore::open_in_memory().unwrap();
        begin(&store, "s1", 100, true).unwrap();
        store.spawn_seat("web-2", "web", 100).unwrap();
        store.note_session("plain", "web-3", 100).unwrap();
        assert_eq!(begin(&store, "s2", 101, true).unwrap(), "web-4");
    }

    #[test]
    fn a_base_nobody_typed_does_not_take_over_a_plain_name() {
        let store = SqliteStore::open_in_memory().unwrap();
        store.note_session("plain", "web", 100).unwrap();
        let session = Session {
            id: "s1",
            starting: true,
            now: 101,
            derived: true,
        };
        let got = claim(&store, "web", &session, (true, false, false), &|| true);
        assert_eq!(got.unwrap(), "web-2");
    }

    #[test]
    fn past_the_last_number_the_base_name_is_refused_as_held() {
        let store = SqliteStore::open_in_memory().unwrap();
        for n in 1..=SEAT_NUMBERS {
            let got = begin(&store, &format!("s{n}"), 100, true).unwrap();
            assert_eq!(got, numbered_name("web", n));
        }
        let e = begin(&store, "one-more", 101, true).unwrap_err();
        assert!(held(&e), "{e}");
    }

    #[test]
    fn only_a_start_moves_a_session_off_a_number_taken_while_it_was_away() {
        let store = SqliteStore::open_in_memory().unwrap();
        assert_eq!(begin(&store, "s1", 0, true).unwrap(), "web");
        assert_eq!(begin(&store, "s2", 1000, true).unwrap(), "web");
        // a later hook (a compaction too) is told it lost the seat, as before
        assert!(begin(&store, "s1", 1001, false).is_err());
        assert_eq!(begin(&store, "s1", 1002, true).unwrap(), "web-2");
    }

    #[test]
    fn the_channel_server_and_the_hooks_of_a_session_settle_the_same_number() {
        let store = SqliteStore::open_in_memory().unwrap();
        let at = now();
        begin(&store, "s1", at, true).unwrap();
        assert_eq!(channel(&store, "s2"), "web-2");
        assert_eq!(begin(&store, "s2", at, true).unwrap(), "web-2");
        assert_eq!(channel(&store, "s1"), "web");
    }

    #[test]
    fn a_command_looks_for_no_session_until_a_second_number_exists() {
        let store = SqliteStore::open_in_memory().unwrap();
        let never = || -> Option<String> { panic!("no session is looked for") };
        let got = command(&store, ("web", false), Call::default(), never, &|_| true).unwrap();
        assert_eq!(got, "web");
    }
}

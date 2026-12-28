//! Seats at the edge of a call (#2771): what a typed `KLATCH_NAME` becomes at a hook, and `klatch seat claim`.
//! The rule is `domain::seat`, the record is the store's; this decides only what the caller is told and whether it goes on.

use crate::domain::{
    ClaimMode, Error, KIND_DYNAMIC, RULE_CREDENTIAL, RULE_NOT_SPAWNED, RULE_RELEASED,
    RULE_SUPERSEDED, SeatClaim, SeatOutcome, holder_alive, shown, valid_name, valid_session_id,
};
use crate::gateway::LeaseSource;
use crate::harness::Verdict;
use crate::store::Store;
use anyhow::Result;

/// Whether the hook goes on as the member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeatStep {
    Proceed,
    /// A late SessionEnd of a displaced session: it only records itself, and nothing else of the hook runs.
    EndOnly,
}

/// `KLATCH_SEAT=dynamic` is how a child session claims the seat its parent spawned for it (#2771).
pub(crate) fn asked_dynamic() -> bool {
    std::env::var("KLATCH_SEAT").is_ok_and(|v| v == KIND_DYNAMIC)
}

/// `KLATCH_SEAT=ephemeral` keeps a typed name a shared, session-long one, as before.
pub(crate) fn opted_out() -> bool {
    std::env::var("KLATCH_SEAT").is_ok_and(|v| v == "ephemeral")
}

/// A holder whose session process still runs is heard from now (#3410): an idle session runs no hook, so its lease
/// lapses while it is still there. Called before a claim that could displace it; `running` is asked only about a
/// holder that is not the claimant and whose lease has lapsed.
pub(super) fn keep_running_holder(
    store: &dyn Store,
    name: &str,
    claimant: &str,
    now: i64,
    running: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let Some(seat) = store.seat_record(name)? else {
        return Ok(());
    };
    let other = !seat.holder.is_empty() && seat.holder != claimant;
    if other && !holder_alive(&seat, now) && running(&seat.holder) {
        // the holder is not displaced here, so this only renews its lease
        store.seat_superseded_by(name, &seat.holder, now)?;
    }
    Ok(())
}

/// Whether the harness registry shows the process of `session` still running. A session no record shows (another
/// machine, a bot, a registry that moved) is judged by its lease alone, as before.
pub(super) fn holder_running(session: &str, now: i64) -> bool {
    let Some(home) = std::env::var_os("HOME") else {
        return false;
    };
    let now_ms = u64::try_from(now).unwrap_or(0).saturating_mul(1000);
    super::codex_harness::lease_source(std::path::Path::new(&home))
        .observe(session, session, now_ms)
        .is_some_and(|seen| seen.verdict != Verdict::Gone)
}

/// The refusal of a claim, with the words that say who has the seat and what to do.
pub(super) fn refusal(name: &str, rule: &'static str, holder: &str, age: i64) -> anyhow::Error {
    let reason = match rule {
        RULE_SUPERSEDED => format!(
            "your seat {n} was taken over by session {h}; this session is now unseated: claim another seat, or take this one back with `klatch seat claim {n} --takeover`",
            n = shown(name),
            h = shown(holder)
        ),
        RULE_CREDENTIAL => format!(
            "seat {n} can be taken over only by a session that presents its credential",
            n = shown(name)
        ),
        RULE_RELEASED => format!(
            "seat {n} was released by its parent; this session is unseated",
            n = shown(name)
        ),
        RULE_NOT_SPAWNED => format!(
            "seat {n}: KLATCH_SEAT=dynamic goes only with a name its parent spawned (`klatch seat spawn`), and a spawned name is claimed only with KLATCH_SEAT=dynamic",
            n = shown(name)
        ),
        _ => format!(
            "{n} is held by session {h}, seen {s} s ago; use `klatch seat claim {n} --takeover` to displace it, or pick another name",
            n = shown(name),
            h = shown(holder),
            s = age
        ),
    };
    Error::Refused {
        rule: rule.into(),
        reason,
    }
    .into()
}

/// The refusal of a session id that is empty, too long or outside the alphabet; it does not repeat the id (#2857).
fn bad_session() -> anyhow::Error {
    Error::Invalid(
        "the session id is not valid: 1 to 128 characters of letters, digits, '.', '_', ':' or '-'"
            .into(),
    )
    .into()
}

/// A hook of `session` that typed the name `name`: claim the seat on the first one, keep the lease on the next ones,
/// (`announce`: at a session start, say so once) refuse a session that lost it, and end only the record at the SessionEnd of a session that does not hold it.
#[cfg(test)]
pub(crate) fn at_hook(
    store: &dyn Store,
    name: &str,
    session: &str,
    flags: (bool, bool),
    now: i64,
) -> Result<SeatStep> {
    at_hook_as(store, name, session, flags, (false, now))
}

/// `at_hook`, saying whether the caller asked for a dynamic seat (`KLATCH_SEAT=dynamic`): a spawned name is claimed
/// only by a session that asks, and a session that asks claims only a name its parent spawned.
pub(crate) fn at_hook_as(
    store: &dyn Store,
    name: &str,
    session: &str,
    (session_end, announce): (bool, bool),
    (dynamic, now): (bool, i64),
) -> Result<SeatStep> {
    if !valid_session_id(session) {
        return Err(bad_session());
    }
    if session_end {
        // a name nobody claimed stays a plain member: nothing to release
        if store.seat_record(name)?.is_none() {
            return Ok(SeatStep::Proceed);
        }
        return Ok(if store.release_seat(name, session, now)? {
            SeatStep::Proceed
        } else {
            SeatStep::EndOnly
        });
    }
    let spawned = store
        .seat_record(name)?
        .is_some_and(|seat| seat.kind == KIND_DYNAMIC);
    if spawned != dynamic {
        return Err(refusal(name, RULE_NOT_SPAWNED, "", 0));
    }
    let was_here = store.member_of_session(session)?.as_deref() == Some(name);
    let claim = SeatClaim {
        name,
        session,
        mode: ClaimMode::Implicit,
        proves_credential: false,
        was_here,
    };
    match store.claim_seat(&claim, now)? {
        SeatOutcome::Created { .. } if announce && !dynamic => {
            eprintln!(
                "klatch: {} is now a persistent seat; two sessions can no longer share it silently (KLATCH_SEAT=ephemeral keeps the old behaviour)",
                shown(name)
            );
            Ok(SeatStep::Proceed)
        }
        SeatOutcome::Created { .. } | SeatOutcome::Held { .. } | SeatOutcome::Taken { .. } => {
            Ok(SeatStep::Proceed)
        }
        SeatOutcome::Refused {
            rule,
            holder,
            seen_ago,
        } => Err(refusal(name, rule, &holder, seen_ago)),
    }
}

/// `klatch seat claim NAME [--takeover]` by `session`: the one line it prints.
pub(crate) fn claim_cmd(
    store: &dyn Store,
    name: &str,
    session: &str,
    takeover: bool,
    proves_credential: bool,
    now: i64,
) -> Result<String> {
    if !valid_session_id(session) {
        return Err(bad_session());
    }
    if !valid_name(name) {
        return Err(Error::Invalid(format!(
            "{} is not a seat name: 1 to 40 characters of letters, digits, '.', '_' or '-'",
            shown(name)
        ))
        .into());
    }
    let claim = SeatClaim {
        name,
        session,
        mode: if takeover {
            ClaimMode::Takeover
        } else {
            ClaimMode::Explicit
        },
        proves_credential,
        was_here: false,
    };
    let name = shown(name);
    match store.claim_seat(&claim, now)? {
        SeatOutcome::Created { epoch } => Ok(format!("seat {name} claimed, epoch {epoch}")),
        SeatOutcome::Held { epoch } => Ok(format!(
            "seat {name} is already held by this session, epoch {epoch}"
        )),
        SeatOutcome::Taken { epoch, previous } if previous.is_empty() => {
            Ok(format!("seat {name} claimed, epoch {epoch}"))
        }
        SeatOutcome::Taken { epoch, previous } => Ok(format!(
            "seat {name} taken over from session {}, epoch {epoch}",
            shown(&previous)
        )),
        SeatOutcome::Refused {
            rule,
            holder,
            seen_ago,
        } => Err(refusal(&name, rule, &holder, seen_ago)),
    }
}

/// `klatch seat claim NAME [--takeover] [--session ID]`: the session is the one named, else the coding session found
/// above this process. A caller that holds the seat's credential (`KLATCH_IDENTITY_FILE`) proves it; nothing else does.
pub fn run_claim(name: &str, takeover: bool, session: Option<String>) -> Result<()> {
    let session = match session {
        Some(s) => s,
        None => {
            super::identity::discover_session()
                .map_err(|_| {
                    Error::Invalid(
                        "no coding session was found above this process; pass --session ID".into(),
                    )
                })?
                .session_id
        }
    };
    let store = super::custody::open_store(&super::db_path()?)?;
    let at = super::now();
    let proves = proves_credential(&store, name, at);
    if !takeover {
        keep_running_holder(&store, name, &session, at, &|holder| {
            holder_running(holder, at)
        })?;
    }
    let line = claim_cmd(&store, name, &session, takeover, proves, at)?;
    Ok(writeln_line(&mut std::io::stdout(), &line)?)
}

/// One line to `out`, as it is (the text was shown when it was made).
pub(super) fn writeln_line(out: &mut impl std::io::Write, line: &str) -> std::io::Result<()> {
    out.write_all(line.as_bytes())?;
    out.write_all(b"\n")
}

/// Whether this process holds a live credential for exactly the seat `name`.
fn proves_credential(store: &crate::store::SqliteStore, name: &str, at: i64) -> bool {
    let Some(path) = std::env::var_os("KLATCH_IDENTITY_FILE") else {
        return false;
    };
    crate::keys::Bundle::read(std::path::Path::new(&path))
        .ok()
        .filter(|b| b.member == name)
        .is_some_and(|b| crate::gateway::check_credential(store, at, &b.member, &b.token).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::RULE_HELD;
    use crate::store::{CredentialStore, MemberStore, SqliteStore};

    fn store() -> SqliteStore {
        SqliteStore::open_in_memory().unwrap()
    }

    fn rule_of(e: &anyhow::Error) -> String {
        match e.downcast_ref::<Error>() {
            Some(Error::Refused { rule, .. }) => rule.clone(),
            other => format!("not a refusal: {other:?}"),
        }
    }

    #[test]
    fn a_typed_name_becomes_a_seat_at_its_first_hook_and_the_same_session_goes_on() {
        let s = store();
        assert_eq!(
            at_hook(&s, "landing", "s1", (false, false), 10).unwrap(),
            SeatStep::Proceed
        );
        assert_eq!(s.seat_record("landing").unwrap().unwrap().holder, "s1");
        assert_eq!(
            at_hook(&s, "landing", "s1", (false, false), 20).unwrap(),
            SeatStep::Proceed
        );
        assert_eq!(s.seat_record("landing").unwrap().unwrap().epoch, 1);
    }

    #[test]
    fn a_second_new_session_on_a_live_seat_is_refused_naming_the_holder() {
        let s = store();
        at_hook(&s, "landing", "s1", (false, false), 10).unwrap();
        let e = at_hook(&s, "landing", "s2", (false, false), 20).unwrap_err();
        assert_eq!(rule_of(&e), RULE_HELD);
        assert!(e.to_string().contains("s1"), "{e}");
        assert!(e.to_string().contains("--takeover"), "{e}");
    }

    #[test]
    fn a_displaced_session_is_refused_as_superseded_at_its_next_hook() {
        let s = store();
        at_hook(&s, "landing", "s1", (false, false), 10).unwrap();
        s.note_session("s1", "landing", 10).unwrap();
        let out = claim_cmd(&s, "landing", "s2", true, false, 20).unwrap();
        assert!(out.contains("epoch 2"), "{out}");
        let e = at_hook(&s, "landing", "s1", (false, false), 21).unwrap_err();
        assert_eq!(rule_of(&e), "seat-superseded");
        assert!(e.to_string().contains("s2"), "{e}");
        assert_eq!(
            at_hook(&s, "landing", "s2", (false, false), 22).unwrap(),
            SeatStep::Proceed
        );
    }

    #[test]
    fn a_late_session_end_of_a_displaced_session_only_records_itself() {
        let s = store();
        at_hook(&s, "landing", "s1", (false, false), 10).unwrap();
        claim_cmd(&s, "landing", "s2", true, false, 20).unwrap();
        assert_eq!(
            at_hook(&s, "landing", "s1", (true, false), 30).unwrap(),
            SeatStep::EndOnly
        );
        assert_eq!(s.seat_record("landing").unwrap().unwrap().holder, "s2");
        // the holder's own end releases the seat and goes on
        assert_eq!(
            at_hook(&s, "landing", "s2", (true, false), 31).unwrap(),
            SeatStep::Proceed
        );
        assert_eq!(s.seat_record("landing").unwrap().unwrap().holder, "");
    }

    #[test]
    fn a_restart_after_a_clean_end_takes_the_unheld_seat_without_takeover() {
        let s = store();
        at_hook(&s, "landing", "s1", (false, false), 10).unwrap();
        at_hook(&s, "landing", "s1", (true, false), 11).unwrap();
        assert_eq!(
            at_hook(&s, "landing", "s2", (false, false), 12).unwrap(),
            SeatStep::Proceed
        );
        assert_eq!(s.seat_record("landing").unwrap().unwrap().epoch, 2);
    }

    #[test]
    fn a_session_end_under_a_name_with_no_seat_is_not_ours_to_handle() {
        let s = store();
        assert_eq!(
            at_hook(&s, "plain", "s1", (true, false), 5).unwrap(),
            SeatStep::Proceed
        );
        assert!(s.seat_record("plain").unwrap().is_none());
    }

    #[test]
    fn the_cli_claim_without_takeover_is_refused_on_a_live_holder_and_says_how_to_displace() {
        let s = store();
        claim_cmd(&s, "landing", "s1", false, false, 10).unwrap();
        let e = claim_cmd(&s, "landing", "s2", false, false, 20).unwrap_err();
        assert_eq!(rule_of(&e), RULE_HELD);
        assert!(e.to_string().contains("--takeover"), "{e}");
        let again = claim_cmd(&s, "landing", "s1", false, false, 21).unwrap();
        assert!(again.contains("already"), "{again}");
    }

    #[test]
    fn a_credentialed_seat_refuses_a_takeover_without_its_credential() {
        let s = store();
        s.issue_credential(
            &crate::store::NewCredential {
                member: "landing",
                token_hash: b"h",
                clearance: "public",
                parent: "human",
                ttl: 3600,
                max_life: 0,
            },
            0,
        )
        .unwrap();
        claim_cmd(&s, "landing", "s1", false, true, 10).unwrap();
        let e = claim_cmd(&s, "landing", "s2", true, false, 11).unwrap_err();
        assert_eq!(rule_of(&e), "seat-credential");
        assert!(claim_cmd(&s, "landing", "s2", true, true, 12).is_ok());
    }

    #[test]
    fn a_session_id_that_is_empty_or_has_spaces_is_refused_at_both_entry_points_without_being_echoed()
     {
        let s = store();
        for bad in ["", "evil id\nforged=1"] {
            let e = at_hook(&s, "landing", bad, (false, false), 1).unwrap_err();
            assert!(!e.to_string().contains("forged"), "{e}");
            let e = claim_cmd(&s, "landing", bad, false, false, 1).unwrap_err();
            assert!(!e.to_string().contains("forged"), "{e}");
        }
        assert!(s.seat_record("landing").unwrap().is_none());
        assert!(claim_cmd(&s, "landing", "ok.id:1", false, false, 2).is_ok());
    }

    #[test]
    fn a_running_holder_is_kept_and_a_gone_one_is_displaced() {
        let s = store();
        at_hook(&s, "landing", "s1", (false, false), 10).unwrap();
        keep_running_holder(&s, "landing", "s2", 1_000, &|h| h == "s1").unwrap();
        let e = at_hook(&s, "landing", "s2", (false, false), 1_000).unwrap_err();
        assert!(e.to_string().contains("held by session s1"), "{e}");
        keep_running_holder(&s, "landing", "s2", 2_000, &|_| false).unwrap();
        at_hook(&s, "landing", "s2", (false, false), 2_000).unwrap();
    }

    #[test]
    fn the_process_is_asked_about_only_for_another_holder_past_its_lease() {
        let s = store();
        let never = |_: &str| -> bool { panic!("asked") };
        keep_running_holder(&s, "landing", "s1", 10, &never).unwrap();
        at_hook(&s, "landing", "s1", (false, false), 10).unwrap();
        keep_running_holder(&s, "landing", "s1", 1_000, &never).unwrap();
        keep_running_holder(&s, "landing", "s2", 20, &never).unwrap();
    }
}

//! Dynamic seats at the edge of a call (#2771): `klatch seat spawn --name NAME --kind dynamic` and `klatch seat release
//! NAME`, both run by the parent. The rules are `domain::seat_dynamic`, the records are the store's; this decides only
//! what the caller is told. A child session claims its seat at its hooks with `KLATCH_SEAT=dynamic` (`seat::at_hook_as`).

use crate::domain::{
    Error, KIND_DYNAMIC, MAX_DYNAMIC_PER_PARENT, RULE_CAP, RULE_EXISTS, RULE_NOT_PARENT,
    RULE_NOT_SPAWNED, RULE_RELEASED, ReleaseOutcome, SpawnOutcome, shown, valid_name,
};
use crate::store::Store;
use anyhow::Result;

/// The refusal of a spawn or a release, in fixed words that name only what the caller typed.
fn refused(rule: &'static str, name: &str) -> anyhow::Error {
    let reason = match rule {
        RULE_CAP => format!(
            "you already hold {MAX_DYNAMIC_PER_PARENT} unreleased dynamic seats; release one with `klatch seat release NAME` first"
        ),
        RULE_EXISTS => format!(
            "{} is already a seat or a member, and a spawned name is used once: pick another name",
            shown(name)
        ),
        RULE_NOT_PARENT => format!(
            "seat {} was spawned by another member; only its parent releases it",
            shown(name)
        ),
        RULE_RELEASED => format!("seat {} is already released", shown(name)),
        RULE_NOT_SPAWNED => format!("{} is not a dynamic seat that was spawned", shown(name)),
        _ => format!("seat {} was refused", shown(name)),
    };
    Error::Refused {
        rule: rule.into(),
        reason,
    }
    .into()
}

/// The refusal of a kind other than `dynamic`; it does not repeat what was typed.
fn bad_kind() -> anyhow::Error {
    Error::Invalid("only --kind dynamic can be spawned".into()).into()
}

/// `klatch seat spawn --name NAME --kind KIND` by the member `parent`: the one line it prints.
pub(crate) fn spawn_cmd(
    store: &dyn Store,
    (name, kind): (&str, &str),
    parent: &str,
    now: i64,
) -> Result<String> {
    if kind != KIND_DYNAMIC {
        return Err(bad_kind());
    }
    if !valid_name(name) {
        return Err(Error::Invalid(format!(
            "{} is not a seat name: 1 to 40 characters of letters, digits, '.', '_' or '-'",
            shown(name)
        ))
        .into());
    }
    match store.spawn_seat(name, parent, now)? {
        SpawnOutcome::Spawned => Ok(format!(
            "seat {n} spawned; its session claims it with KLATCH_SEAT=dynamic and KLATCH_NAME={n}",
            n = shown(name)
        )),
        SpawnOutcome::Refused(rule) => Err(refused(rule, name)),
    }
}

/// `klatch seat release NAME` by the member `parent`: the one line it prints.
pub(crate) fn release_cmd(store: &dyn Store, name: &str, parent: &str, now: i64) -> Result<String> {
    match store.release_dynamic_seat(name, parent, now)? {
        ReleaseOutcome::Released { unread: 0 } => Ok(format!("seat {} released", shown(name))),
        ReleaseOutcome::Released { unread } => Ok(format!(
            "seat {} released with {unread} unread; you are told once at your next hook",
            shown(name)
        )),
        ReleaseOutcome::Refused(rule) => Err(refused(rule, name)),
    }
}

/// The member that runs `klatch seat spawn` or `release`: the typed name, a key bundle's member or the discovered
/// session, as for any command that acts as a member.
fn parent_of(who: &super::Who, store: &crate::store::SqliteStore) -> Result<String> {
    let caller = super::identity::identify(who, super::Call::default(), store)?
        .ok_or_else(|| Error::Invalid("no caller was found".into()))?;
    Ok(caller.principal.member)
}

/// `klatch seat spawn --name NAME --kind dynamic`.
pub fn run_spawn(who: &super::Who, name: &str, kind: &str) -> Result<()> {
    let store = super::custody::open_store(&super::db_path()?)?;
    let parent = parent_of(who, &store)?;
    let line = spawn_cmd(&store, (name, kind), &parent, super::now())?;
    Ok(super::seat::writeln_line(&mut std::io::stdout(), &line)?)
}

/// `klatch seat release NAME`.
pub fn run_release(who: &super::Who, name: &str) -> Result<()> {
    let store = super::custody::open_store(&super::db_path()?)?;
    let parent = parent_of(who, &store)?;
    let line = release_cmd(&store, name, &parent, super::now())?;
    Ok(super::seat::writeln_line(&mut std::io::stdout(), &line)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::member::seat::{SeatStep, at_hook, at_hook_as};
    use crate::store::{MemberStore, SqliteStore};

    fn rule_of(e: &anyhow::Error) -> String {
        match e.downcast_ref::<Error>() {
            Some(Error::Refused { rule, .. }) => rule.clone(),
            other => format!("not a refusal: {other:?}"),
        }
    }

    fn child_hook(s: &SqliteStore, name: &str, session: &str, now: i64) -> Result<SeatStep> {
        at_hook_as(s, name, session, (false, false), (true, now))
    }

    #[test]
    fn a_spawn_tells_how_the_child_claims_and_only_the_dynamic_kind_is_spawned() {
        let s = SqliteStore::open_in_memory().unwrap();
        let line = spawn_cmd(&s, ("review-3", "dynamic"), "lead", 1).unwrap();
        assert!(line.contains("KLATCH_SEAT=dynamic"), "{line}");
        assert!(line.contains("KLATCH_NAME=review-3"), "{line}");
        for kind in ["persistent", "ephemeral", "", "Dynamic"] {
            let e = spawn_cmd(&s, ("other", kind), "lead", 1).unwrap_err();
            assert!(
                matches!(e.downcast_ref::<Error>(), Some(Error::Invalid(_))),
                "{kind}"
            );
        }
        let e = spawn_cmd(&s, ("bad name", "dynamic"), "lead", 1).unwrap_err();
        assert!(matches!(e.downcast_ref::<Error>(), Some(Error::Invalid(_))));
        assert!(s.seat_record("other").unwrap().is_none());
    }

    #[test]
    fn the_ninth_spawn_is_refused_with_the_cap_and_a_taken_name_with_exists() {
        let s = SqliteStore::open_in_memory().unwrap();
        for n in 0..8 {
            spawn_cmd(&s, (&format!("kid-{n}"), "dynamic"), "lead", 1).unwrap();
        }
        let e = spawn_cmd(&s, ("kid-8", "dynamic"), "lead", 2).unwrap_err();
        assert_eq!(rule_of(&e), "seat-cap");
        let e = spawn_cmd(&s, ("kid-0", "dynamic"), "other", 2).unwrap_err();
        assert_eq!(rule_of(&e), "seat-exists");
    }

    #[test]
    fn the_child_claims_with_the_dynamic_word_and_a_plain_typed_name_or_a_stray_word_is_refused() {
        let s = SqliteStore::open_in_memory().unwrap();
        spawn_cmd(&s, ("review-3", "dynamic"), "lead", 1).unwrap();
        // a typed name alone does not claim a spawned seat
        let e = at_hook(&s, "review-3", "c1", (false, true), 2).unwrap_err();
        assert_eq!(rule_of(&e), RULE_NOT_SPAWNED);
        // the dynamic word for a name nobody spawned is refused, and creates nothing
        let e = child_hook(&s, "made-up", "c1", 2).unwrap_err();
        assert_eq!(rule_of(&e), RULE_NOT_SPAWNED);
        assert!(s.seat_record("made-up").unwrap().is_none());
        // the dynamic word for a persistent seat is refused too
        at_hook(&s, "landing", "p1", (false, false), 2).unwrap();
        let e = child_hook(&s, "landing", "c1", 3).unwrap_err();
        assert_eq!(rule_of(&e), RULE_NOT_SPAWNED);
        // the right pair claims it, and the next hook of the same session goes on
        assert_eq!(
            child_hook(&s, "review-3", "c1", 4).unwrap(),
            SeatStep::Proceed
        );
        assert_eq!(
            child_hook(&s, "review-3", "c1", 5).unwrap(),
            SeatStep::Proceed
        );
        assert_eq!(s.seat_record("review-3").unwrap().unwrap().holder, "c1");
        // a second session on it is refused while the first lives
        let e = child_hook(&s, "review-3", "c2", 6).unwrap_err();
        assert_eq!(rule_of(&e), "seat-held");
    }

    #[test]
    fn a_release_unseats_the_child_at_its_next_hook_and_only_the_parent_may_release() {
        let s = SqliteStore::open_in_memory().unwrap();
        spawn_cmd(&s, ("review-3", "dynamic"), "lead", 1).unwrap();
        child_hook(&s, "review-3", "c1", 2).unwrap();
        let e = release_cmd(&s, "review-3", "intruder", 3).unwrap_err();
        assert_eq!(rule_of(&e), "seat-not-parent");
        assert_eq!(
            release_cmd(&s, "review-3", "lead", 4).unwrap(),
            "seat review-3 released"
        );
        let e = child_hook(&s, "review-3", "c1", 5).unwrap_err();
        assert_eq!(rule_of(&e), "seat-released");
        assert!(e.to_string().contains("released"), "{e}");
        // the child's late SessionEnd records itself and nothing else
        assert_eq!(
            at_hook_as(&s, "review-3", "c1", (true, false), (true, 6)).unwrap(),
            SeatStep::EndOnly
        );
        let e = release_cmd(&s, "review-3", "lead", 7).unwrap_err();
        assert_eq!(rule_of(&e), "seat-released");
    }
}

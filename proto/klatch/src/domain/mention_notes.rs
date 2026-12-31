//! What a post says about the `@name`s in it (#2777): a name that is no member of the room (a prefix such as `@product`
//! for `product-fb` reaches no one, and a restarted session is a new name, #2771), and a member not seen for a while,
//! which is probably idle without a wake watcher and sees the post only at its next prompt. Notes, never errors: the
//! post is made either way.

use crate::domain::board::{MEMBER_ACTIVE_SECS, age_phrase};
use crate::domain::flat;
use crate::domain::{MemberInfo, NEVER_SEEN, mentions, secs_between};

/// A member not seen for this long is not being polled by a live watcher (a watcher touches presence every few
/// seconds) and a working session runs a klatch command far more often.
pub const QUIET_SECS: i64 = 180;

/// Whether `name` is worth listing: not empty, not the `@all` broadcast, and not listed already.
fn is_new_name(found: &[String], name: &str) -> bool {
    !name.is_empty() && name != "all" && !found.iter().any(|n| n == name)
}

/// The `@name`s in `body`, each once, without a trailing full stop. `@all` is left out: it is a broadcast.
fn named(body: &str) -> Vec<String> {
    let name_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let mut found: Vec<String> = Vec::new();
    for (i, _) in body.match_indices('@') {
        if body[..i].chars().next_back().is_some_and(name_char) {
            continue;
        }
        let rest = &body[i + 1..];
        let end = rest.find(|c: char| !name_char(c)).unwrap_or(rest.len());
        let name = rest[..end].trim_end_matches('.');
        if is_new_name(&found, name) {
            found.push(name.to_string());
        }
    }
    found
}

/// The `@name`s of a post by `me` that no member of the room bears, in the order named (#3188). A name that is a member is
/// not listed whatever its state; this is only who cannot have been addressed at all.
pub fn absent_names(body: &str, me: &str, members: &[MemberInfo]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in named(body) {
        if name != me && !members.iter().any(|m| m.name == name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// What klatch saw of an addressee that was seen a while ago, or `None` when it is fresh, never seen, or has no live
/// session at all (`gone_note` speaks for that case).
fn quiet_state(name: &str, m: &MemberInfo, now: i64) -> Option<String> {
    let quiet = m.last_seen != NEVER_SEEN
        && secs_between(now, m.last_seen) > QUIET_SECS
        && !no_live_session(m, now);
    quiet.then(|| {
        format!(
            "klatch: @{name} was last seen {} ago; if it is idle or has ended it is not watching for mail: it sees this at its next prompt or start (a headless worker that is still working sees it after its next tool call).",
            age_phrase(secs_between(now, m.last_seen))
        )
    })
}

/// The same for an addressee seen just now (#3252): a session or a watcher of it ran something. Never a claim that it
/// has read or will read the message.
fn active_state(name: &str, m: &MemberInfo, now: i64) -> Option<String> {
    let active = m.last_seen != NEVER_SEEN
        && secs_between(now, m.last_seen) <= QUIET_SECS
        && !no_live_session(m, now);
    active.then(|| {
        format!(
            "klatch: @{name} was seen {} ago (working or waiting for mail); that is not proof it has read this.",
            age_phrase(secs_between(now, m.last_seen))
        )
    })
}

/// The note for the one addressee of a private ask: seen just now or a while ago. A gone one is `gone_note`'s.
pub fn addressee_state(m: &MemberInfo, now: i64) -> Option<String> {
    let name = flat(&m.name);
    active_state(&name, m, now).or_else(|| quiet_state(&name, m, now))
}

/// The note for a member named in a room: its state, and for a quiet one the private way to reach it.
fn room_note(name: &str, m: &MemberInfo, now: i64) -> Option<String> {
    active_state(name, m, now).or_else(|| {
        quiet_state(name, m, now).map(|s| {
            format!("{s} For one recipient `klatch dm {name} \"<text>\"` is private; `klatch who --all` lists everyone.")
        })
    })
}

/// The members whose name is `name` plus a dash, or that `name` extends with a dash: a prefix mistake or a restart.
fn like_names<'a>(name: &str, me: &str, members: &'a [MemberInfo]) -> Vec<&'a str> {
    let is_like = |m: &MemberInfo| {
        m.name != me
            && (m.name.starts_with(&format!("{name}-"))
                || name.starts_with(&format!("{}-", m.name)))
    };
    members
        .iter()
        .filter(|m| is_like(m))
        .map(|m| m.name.as_str())
        .collect()
}

/// The note for a `@name` that no member of the room bears, with the members it may have meant.
fn unknown_note(name: &str, me: &str, members: &[MemberInfo]) -> String {
    let like = like_names(name, me, members);
    if like.is_empty() {
        return format!(
            "klatch: no member named @{name} in this room, so no one is addressed; `klatch who --all` lists the members."
        );
    }
    let guesses: Vec<String> = like.iter().map(|n| format!("@{n}")).collect();
    format!(
        "klatch: no member named @{name}, so no one is addressed. Did you mean {}? A restarted session is a new name; `klatch who --all` shows the current ones.",
        guesses.join(" or ")
    )
}

/// The notes for a post by `me` with `body`, given the room's members at `now`. At most one line per name.
pub fn mention_notes(body: &str, me: &str, members: &[MemberInfo], now: i64) -> Vec<String> {
    let mut notes = Vec::new();
    for name in named(body).into_iter().filter(|n| n != me) {
        match members.iter().find(|m| m.name == name) {
            Some(m) if mentions(body, &m.name) => notes.extend(room_note(&name, m, now)),
            Some(_) => {}
            None => notes.push(unknown_note(&name, me, members)),
        }
    }
    notes
}

/// Seconds within which the same sender is not told again that the same addressee is not running.
pub const GONE_QUIET_SECS: i64 = 300;

/// Whether a member has no live session: it said `done`, or it was last seen longer ago than the active window (or
/// never). Liveness as klatch records it, not a promise about the session.
pub fn is_gone(m: &MemberInfo, now: i64) -> bool {
    let done = m.status.as_deref().is_some_and(|s| s.starts_with("done"));
    done || m.last_seen == NEVER_SEEN || secs_between(now, m.last_seen) > MEMBER_ACTIVE_SECS
}

/// Whether `m` has no live session to read a post: it is gone (see `is_gone`), or its persistent seat has no holder
/// (#2771). A holder whose lease lapsed is judged by the member's own liveness, so a quiet session is not called gone.
/// A record that never saw the member (a dm room it has not read) does not outweigh a live holder of its seat (#3474).
pub fn no_live_session(m: &MemberInfo, now: i64) -> bool {
    let done = m.status.as_deref().is_some_and(|s| s.starts_with("done"));
    let holder = m.seat.as_ref().map(|s| (s.holder.is_empty(), s.live));
    if m.last_seen == NEVER_SEEN && !done && holder == Some((false, true)) {
        return false;
    }
    is_gone(m, now) || holder.is_some_and(|(unheld, _)| unheld)
}

/// The live members in the same place as `m` (same repository and directory name), as a labelled guess at who
/// replaced it: klatch holds no successor link (#2771), so this is only where it was seen.
fn same_place_guess(m: &MemberInfo, members: &[MemberInfo], now: i64) -> Option<String> {
    let place = m.place.as_ref().filter(|p| p.directory.is_some())?;
    let found: Vec<String> = members
        .iter()
        .filter(|o| o.name != m.name && !is_gone(o, now) && o.place.as_ref() == Some(place))
        .map(|o| format!("@{}", flat(&o.name)))
        .collect();
    (!found.is_empty()).then(|| format!("{} (a guess: same directory)", found.join(" or ")))
}

/// The one line for a post or dm to `m` when it is not running (#2841), or `None` when it is. It says what klatch
/// knows (status, how long ago) and that nobody is waiting, so the sender does not report a wait that did not happen.
/// What becomes of the mail depends on the seat (#2771): a persistent seat keeps it for the next session that claims
/// the seat; an ephemeral name ended with its session, a restarted session is a new name, and `members` may show a
/// live member in the same directory as a labelled guess.
pub fn gone_note(m: &MemberInfo, members: &[MemberInfo], now: i64) -> Option<String> {
    if !no_live_session(m, now) {
        return None;
    }
    let state = match m.status.as_deref() {
        Some(s) if s.starts_with("done") => format!("said done {}", ago(m, now)),
        _ if m.last_seen == NEVER_SEEN => "has not been seen in a room you share".to_string(),
        _ => format!(
            "was last seen {} ago",
            age_phrase(secs_between(now, m.last_seen))
        ),
    };
    let name = flat(&m.name);
    let fate = if m.seat.is_some() {
        format!(
            "it is a persistent seat, so this is kept for the next session that claims it (`klatch seat claim {name}`)"
        )
    } else {
        let guess = same_place_guess(m, members, now)
            .map(|g| format!(" Possibly its successor: {g}."))
            .unwrap_or_default();
        format!(
            "it is an ephemeral name that ended with its session, so a restarted session is a new name and this is read only if the name starts again.{guess} `klatch who --all` lists the current members"
        )
    };
    Some(format!(
        "klatch: {name} {state} and has no live session, so nobody is waiting for this now; {fate}. Do not report a wait: `klatch wait ... --timeout 300` and report only the time it returns."
    ))
}

fn ago(m: &MemberInfo, now: i64) -> String {
    let since = if m.status_ts > 0 {
        m.status_ts
    } else {
        m.last_seen
    };
    format!("{} ago", age_phrase(secs_between(now, since)))
}

/// The members `body` names with `@name` that are not running, each with its note, for the poster `me` (#2841).
pub fn gone_mentions(
    body: &str,
    me: &str,
    members: &[MemberInfo],
    now: i64,
) -> Vec<(String, String)> {
    named(body)
        .into_iter()
        .filter(|n| n != me)
        .filter_map(|n| {
            let m = members
                .iter()
                .find(|m| m.name == n && mentions(body, &m.name))?;
            gone_note(m, members, now).map(|note| (n, note))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, last_seen: i64) -> MemberInfo {
        MemberInfo {
            name: name.into(),
            last_seen,
            joined: 0,
            status: None,
            status_ts: 0,
            parent: None,
            parked: None,
            kind: None,
            place: None,
            mode: None,
            advisory: false,
            evidence: Default::default(),
            harness_shown: None,
            declared_harness: None,
            seat: None,
        }
    }

    const NOW: i64 = 10_000;

    #[test]
    fn a_prefix_of_a_live_name_says_which_member_was_meant() {
        let members = [member("product-fb", NOW - 5), member("landing-50", NOW)];
        let notes = mention_notes("@product please reply", "landing-50", &members, NOW);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("no member named @product"), "{notes:?}");
        assert!(notes[0].contains("@product-fb"), "{notes:?}");
    }

    #[test]
    fn a_name_nobody_has_says_so_without_a_guess() {
        let members = [member("product-fb", NOW)];
        let notes = mention_notes("@nobody hi", "landing-50", &members, NOW);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("no member named @nobody"));
        assert!(!notes[0].contains("Did you mean"));
    }

    #[test]
    fn a_member_not_seen_for_a_while_is_said_to_see_the_post_at_its_next_prompt() {
        let members = [member("product-fb", NOW - 300)];
        let notes = mention_notes("@product-fb are you there?", "landing-50", &members, NOW);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("last seen 5m ago"), "{notes:?}");
        assert!(notes[0].contains("next prompt"), "{notes:?}");
        assert!(
            notes[0].contains("next prompt or start") && notes[0].contains("tool call"),
            "a headless worker, working or ended, is named: {notes:?}"
        );
    }

    #[test]
    fn a_member_seen_lately_is_said_to_be_seen_and_the_poster_and_a_broadcast_say_nothing() {
        let members = [
            member("product-fb", NOW - 10),
            member("landing-50", NOW - 9000),
        ];
        let notes = mention_notes("@product-fb hi", "landing-50", &members, NOW);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("seen 10s ago"), "{notes:?}");
        assert!(notes[0].contains("not proof"), "{notes:?}");
        assert!(mention_notes("note to self @landing-50", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("@all the build is red", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("no mention here", "landing-50", &members, NOW).is_empty());
    }

    #[test]
    fn an_address_and_a_sentence_end_are_not_a_name() {
        let members = [member("bob", NOW)];
        assert!(mention_notes("mail me at a@example.com", "x", &members, NOW).is_empty());
        let notes = mention_notes("thanks @bob.", "x", &members, NOW);
        assert!(
            notes.len() == 1 && notes[0].contains("@bob was seen"),
            "{notes:?}"
        );
    }

    #[test]
    fn a_name_is_noted_once_however_often_it_is_written() {
        let notes = mention_notes("@ghost and @ghost again", "x", &[], NOW);
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn a_done_member_is_said_to_have_no_live_session_and_not_to_be_waiting() {
        let mut m = member("marketing", NOW - 50_000);
        m.status = Some("done leaving".into());
        m.status_ts = NOW - 50_000;
        let note = gone_note(&m, &[], NOW).unwrap();
        assert!(note.contains("marketing said done 13h ago"), "{note}");
        assert!(note.contains("no live session"), "{note}");
        assert!(note.contains("--timeout 300"), "{note}");
    }

    #[test]
    fn a_member_unseen_past_the_active_window_has_no_live_session_but_a_live_one_has_no_note() {
        let note = gone_note(&member("bob", NOW - 3600), &[], NOW).unwrap();
        assert!(note.contains("last seen 1h ago"), "{note}");
        assert!(gone_note(&member("bob", NOW - 30), &[], NOW).is_none());
    }

    #[test]
    fn a_done_mention_gets_the_gone_note_and_not_the_quiet_one() {
        let mut m = member("marketing", NOW - 50_000);
        m.status = Some("done".into());
        let members = [m];
        assert!(mention_notes("@marketing hi there", "me", &members, NOW).is_empty());
        let g = gone_mentions("@marketing hi there", "me", &members, NOW);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].0, "marketing");
    }

    fn persistent(mut m: MemberInfo, holder: &str, live: bool) -> MemberInfo {
        m.seat = Some(crate::domain::SeatShown {
            kind: "persistent".into(),
            holder: holder.into(),
            live,
        });
        m
    }

    fn placed(mut m: MemberInfo, dir: &str) -> MemberInfo {
        m.place = Some(crate::domain::MemberPlace {
            repository: Some("git:abc".into()),
            directory: Some(dir.into()),
            scope_differs: false,
        });
        m
    }

    #[test]
    fn an_ended_ephemeral_name_is_said_to_be_gone_for_good_not_saved_for_a_session_of_that_name() {
        let mut m = member("landing-e7", NOW - 5000);
        m.status = Some("done session ended".into());
        let note = gone_note(&m, &[], NOW).unwrap();
        assert!(note.contains("ephemeral"), "{note}");
        assert!(note.contains("a restarted session is a new name"), "{note}");
        assert!(!note.contains("saved and read when a session"), "{note}");
    }

    #[test]
    fn an_ended_name_points_at_a_live_member_in_the_same_directory_labelled_as_a_guess() {
        let mut old = placed(member("landing-e7", NOW - 5000), "landing");
        old.status = Some("done session ended".into());
        let successor = placed(member("landing-ef", NOW - 3), "landing");
        let elsewhere = placed(member("data-2f", NOW - 3), "data");
        let members = [old.clone(), successor, elsewhere];
        let note = gone_note(&old, &members, NOW).unwrap();
        assert!(
            note.contains("@landing-ef (a guess: same directory)"),
            "{note}"
        );
        assert!(!note.contains("data-2f"), "{note}");
    }

    #[test]
    fn a_persistent_seat_with_no_holder_is_kept_for_the_next_claim_even_when_seen_lately() {
        let m = persistent(member("landing", NOW - 30), "", false);
        let note = gone_note(&m, &[], NOW).unwrap();
        assert!(note.contains("persistent seat"), "{note}");
        assert!(note.contains("klatch seat claim landing"), "{note}");
        assert!(!note.contains("ephemeral"), "{note}");
        assert!(note.contains("--timeout 300"), "{note}");
    }

    #[test]
    fn a_persistent_seat_with_a_holder_says_nothing_and_a_silent_one_is_judged_by_the_member() {
        let held = persistent(member("landing", NOW - 30), "s1", true);
        assert!(gone_note(&held, &[], NOW).is_none());
        // the lease lapsed but the member was seen lately: a quiet session, not a gone one
        let lapsed = persistent(member("landing", NOW - 200), "s1", false);
        assert!(gone_note(&lapsed, &[], NOW).is_none());
        let dead = persistent(member("landing", NOW - 5000), "s1", false);
        assert!(
            gone_note(&dead, &[], NOW)
                .unwrap()
                .contains("persistent seat")
        );
    }

    #[test]
    fn an_unheld_persistent_seat_gets_the_gone_note_and_not_the_quiet_one() {
        let m = persistent(member("landing", NOW - 300), "", false);
        let members = [m];
        assert!(mention_notes("@landing hi", "me", &members, NOW).is_empty());
        assert_eq!(gone_mentions("@landing hi", "me", &members, NOW).len(), 1);
    }

    #[test]
    fn a_live_seat_is_not_called_gone_by_a_record_that_never_saw_it() {
        // the row a dm room has for a member that has not read it yet (#3474)
        let m = persistent(member("landing", NEVER_SEEN), "s1", true);
        assert!(gone_note(&m, &[], NOW).is_none());
        assert!(addressee_state(&m, NOW).is_none());
    }

    #[test]
    fn a_never_seen_member_is_said_to_be_unseen_only_in_the_senders_rooms() {
        let note = gone_note(&member("bob", NEVER_SEEN), &[], NOW).unwrap();
        assert!(
            note.contains("has not been seen in a room you share"),
            "{note}"
        );
        assert!(!note.contains("never been seen"), "{note}");
    }
}

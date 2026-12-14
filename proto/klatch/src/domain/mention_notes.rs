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
        if !name.is_empty() && name != "all" && !found.iter().any(|n| n == name) {
            found.push(name.to_string());
        }
    }
    found
}

/// The notes for a post by `me` with `body`, given the room's members at `now`. At most one line per name.
pub fn mention_notes(body: &str, me: &str, members: &[MemberInfo], now: i64) -> Vec<String> {
    let mut notes = Vec::new();
    for name in named(body) {
        if name == me {
            continue;
        }
        match members.iter().find(|m| m.name == name) {
            Some(m) if mentions(body, &m.name) => {
                if m.last_seen != NEVER_SEEN
                    && secs_between(now, m.last_seen) > QUIET_SECS
                    && !is_gone(m, now)
                {
                    notes.push(format!(
                        "klatch: @{name} was last seen {} ago; if it is idle it is not watching for mail and sees this at its next prompt. For one recipient `klatch dm {name} \"<text>\"` is private; `klatch who --all` lists everyone.",
                        age_phrase(secs_between(now, m.last_seen))
                    ));
                }
            }
            Some(_) => {}
            None => {
                let like: Vec<&str> = members
                    .iter()
                    .filter(|m| {
                        m.name != me
                            && (m.name.starts_with(&format!("{name}-"))
                                || name.starts_with(&format!("{}-", m.name)))
                    })
                    .map(|m| m.name.as_str())
                    .collect();
                if like.is_empty() {
                    notes.push(format!(
                        "klatch: no member named @{name} in this room, so no one is addressed; `klatch who --all` lists the members."
                    ));
                } else {
                    notes.push(format!(
                        "klatch: no member named @{name}, so no one is addressed. Did you mean {}? A restarted session is a new name; `klatch who --all` shows the current ones.",
                        like.iter()
                            .map(|n| format!("@{n}"))
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ));
                }
            }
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

/// The one line for a post or dm to `m` when it is not running (#2841), or `None` when it is. It says what klatch
/// knows (status, how long ago) and that nobody is waiting, so the sender does not report a wait that did not happen.
pub fn gone_note(m: &MemberInfo, now: i64) -> Option<String> {
    if !is_gone(m, now) {
        return None;
    }
    let state = match m.status.as_deref() {
        Some(s) if s.starts_with("done") => format!("said done {}", ago(m, now)),
        _ if m.last_seen == NEVER_SEEN => "has never been seen".to_string(),
        _ => format!(
            "was last seen {} ago",
            age_phrase(secs_between(now, m.last_seen))
        ),
    };
    Some(format!(
        "klatch: {} {state} and has no live session, so nobody is waiting for this now; it is saved and read when a session for that name starts. Do not report a wait: `klatch wait ... --timeout 300` and report only the time it returns.",
        flat(&m.name)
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
            gone_note(m, now).map(|note| (n, note))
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
    }

    #[test]
    fn a_member_seen_lately_and_the_poster_and_a_broadcast_say_nothing() {
        let members = [
            member("product-fb", NOW - 10),
            member("landing-50", NOW - 9000),
        ];
        assert!(mention_notes("@product-fb hi", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("note to self @landing-50", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("@all the build is red", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("no mention here", "landing-50", &members, NOW).is_empty());
    }

    #[test]
    fn an_address_and_a_sentence_end_are_not_a_name() {
        let members = [member("bob", NOW)];
        assert!(mention_notes("mail me at a@example.com", "x", &members, NOW).is_empty());
        assert!(mention_notes("thanks @bob.", "x", &members, NOW).is_empty());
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
        let note = gone_note(&m, NOW).unwrap();
        assert!(note.contains("marketing said done 13h ago"), "{note}");
        assert!(note.contains("no live session"), "{note}");
        assert!(note.contains("--timeout 300"), "{note}");
    }

    #[test]
    fn a_member_unseen_past_the_active_window_has_no_live_session_but_a_live_one_has_no_note() {
        let note = gone_note(&member("bob", NOW - 3600), NOW).unwrap();
        assert!(note.contains("last seen 1h ago"), "{note}");
        assert!(gone_note(&member("bob", NOW - 30), NOW).is_none());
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
}

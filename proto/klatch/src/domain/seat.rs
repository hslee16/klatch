//! The seat model (#2771): a seat is a durable name that a session holds. This is the pure part: the record of a seat
//! and the rule that settles a claim on it. The store keeps the record; no I/O here.

/// How long a holder that has not been heard from still counts as alive: past it a holder is dead and a plain claim
/// displaces it, unless its process is still running (#3410; the caller renews such a holder before it claims, so this
/// lease alone judges only a harness with no process evidence). Inside it a plain claim is refused.
pub const SEAT_LEASE_SECS: i64 = 120;

/// The kind of a seat. Only `persistent` is created by this slice; the others are stored words for later.
pub const KIND_PERSISTENT: &str = "persistent";
/// Who may take a held seat over: the same local user (the default), or only a session that presents the seat's credential.
pub const POLICY_SAME_USER: &str = "same-user";
pub const POLICY_CREDENTIAL: &str = "credential";

/// One seat as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatRecord {
    pub name: String,
    pub kind: String,
    /// The session that holds the seat; empty when it is unheld.
    pub holder: String,
    /// Starts at 1 and goes up by one at every change of holder.
    pub epoch: i64,
    pub takeover_policy: String,
    pub created: i64,
    /// When the holder was last heard from.
    pub seen: i64,
    /// The member that spawned a dynamic seat (empty for any other kind).
    pub parent: String,
    /// When the parent released a dynamic seat (0 while it is not released).
    pub released: i64,
}

/// The seat a member name is, as `who` and the board show it (#2771): display only, never read by a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatShown {
    pub kind: String,
    /// The session that holds the seat; empty when it is unheld.
    pub holder: String,
    /// Whether the holder was heard from within the lease.
    pub live: bool,
}

/// The most characters of a holder's session id shown: enough to tell sessions apart, short on one line.
const HOLDER_SHOWN_CHARS: usize = 8;

/// What `who` and the board say of a seat: `persistent, held by session bb9dd9ab`, `persistent, unheld`, or the last
/// holder when it has not been heard from within the lease. The holder is flattened and cut; display only.
pub fn seat_phrase(seat: &SeatShown) -> String {
    let kind = crate::domain::flat(&seat.kind);
    let short: String = crate::domain::flat(&seat.holder)
        .chars()
        .take(HOLDER_SHOWN_CHARS)
        .collect();
    match (seat.holder.is_empty(), seat.live) {
        (true, _) => format!("{kind}, unheld"),
        (false, true) => format!("{kind}, held by session {short}"),
        (false, false) => format!("{kind}, last held by session {short} (not heard from lately)"),
    }
}

/// How a session asks for a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimMode {
    /// A typed name at a hook: it takes a free or dead seat and is refused a live one.
    Implicit,
    /// `klatch seat claim NAME`: the same, said out loud.
    Explicit,
    /// `klatch seat claim NAME --takeover`: it displaces a live holder when the seat's policy allows it.
    Takeover,
}

/// What a claim asks of the rule: who, how, and whether the caller proved the seat's credential.
#[derive(Debug, Clone, Copy)]
pub struct SeatClaim<'a> {
    pub name: &'a str,
    pub session: &'a str,
    pub mode: ClaimMode,
    pub proves_credential: bool,
    /// The session has acted under this name before (a hook of it ran), so a refusal is the loss of a seat it had
    /// (`seat-superseded`) and not a newcomer finding the name held (`seat-held`).
    pub was_here: bool,
}

/// What a claim came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeatOutcome {
    /// The seat did not exist; the session holds it at epoch 1.
    Created { epoch: i64 },
    /// The session already held it.
    Held { epoch: i64 },
    /// The session took it from `previous` (empty when it was unheld) and the epoch went up.
    Taken { epoch: i64, previous: String },
    /// The claim was refused under `rule`; `holder` and `seen_ago` say who has it.
    Refused {
        rule: &'static str,
        holder: String,
        seen_ago: i64,
    },
}

/// The refusal of a write by a session that no longer holds its seat.
pub const RULE_SUPERSEDED: &str = "seat-superseded";
/// The refusal of a claim on a seat a live session holds.
pub const RULE_HELD: &str = "seat-held";
/// The refusal of a claim on a credentialed seat by a caller without its credential.
pub const RULE_CREDENTIAL: &str = "seat-credential";

/// How many sessions may share one typed name as numbered seats (#3453).
pub const SEAT_NUMBERS: usize = 8;

/// The `n`th seat of `base`: `base` itself, then `base-2`, `base-3`, ... (#3453), cut to a member name's 40 characters.
pub fn numbered_name(base: &str, n: usize) -> String {
    if n <= 1 {
        return base.to_string();
    }
    let suffix = format!("-{n}");
    let stem: String = base
        .chars()
        .take(40usize.saturating_sub(suffix.len()))
        .collect();
    format!("{stem}{suffix}")
}

/// Whether `name` is one of the numbered seats of `base`.
pub fn numbered_of(base: &str, name: &str) -> bool {
    (1..=SEAT_NUMBERS).any(|n| numbered_name(base, n) == name)
}

/// The most characters of a session id.
pub const SESSION_ID_MAX: usize = 128;

/// Whether `s` is a session id a seat may be held by.
pub fn valid_session_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= SESSION_ID_MAX
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// Whether the holder of `seat` is alive at `now`.
pub fn holder_alive(seat: &SeatRecord, now: i64) -> bool {
    !seat.holder.is_empty() && now - seat.seen < SEAT_LEASE_SECS
}

/// What a claim comes to against the seat as it is now (`None`: no such seat). The store applies the answer.
pub fn settle(seat: Option<&SeatRecord>, claim: &SeatClaim, now: i64) -> SeatOutcome {
    let Some(seat) = seat else {
        return SeatOutcome::Created { epoch: 1 };
    };
    let refused = |rule| SeatOutcome::Refused {
        rule,
        holder: seat.holder.clone(),
        seen_ago: (now - seat.seen).max(0),
    };
    // a dynamic seat its parent released is closed to every claim, its old holder's too (#2771)
    if seat.kind == crate::domain::KIND_DYNAMIC && seat.released > 0 {
        return refused(crate::domain::RULE_RELEASED);
    }
    // an unheld seat has an empty holder, which no session id may equal (#2857)
    if !seat.holder.is_empty() && seat.holder == claim.session {
        return SeatOutcome::Held { epoch: seat.epoch };
    }
    if seat.takeover_policy == POLICY_CREDENTIAL && !claim.proves_credential {
        return refused(RULE_CREDENTIAL);
    }
    if holder_alive(seat, now) && claim.mode != ClaimMode::Takeover {
        return refused(if claim.was_here {
            RULE_SUPERSEDED
        } else {
            RULE_HELD
        });
    }
    SeatOutcome::Taken {
        epoch: seat.epoch + 1,
        previous: seat.holder.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_name_numbers_from_two_and_stays_a_member_name() {
        assert_eq!(numbered_name("web", 1), "web");
        assert_eq!(numbered_name("web", 2), "web-2");
        let long = "a".repeat(40);
        assert_eq!(numbered_name(&long, 8).len(), 40);
        assert!(numbered_name(&long, 8).ends_with("-8"));
        assert!(numbered_of("web", "web") && numbered_of("web", "web-8"));
        assert!(!numbered_of("web", "web-9") && !numbered_of("web", "web-1"));
        assert!(!numbered_of("web", "website"));
    }

    fn seat(holder: &str, seen: i64, policy: &str) -> SeatRecord {
        SeatRecord {
            name: "landing".into(),
            kind: KIND_PERSISTENT.into(),
            holder: holder.into(),
            epoch: 3,
            takeover_policy: policy.into(),
            created: 0,
            seen,
            parent: String::new(),
            released: 0,
        }
    }

    fn claim(session: &str, mode: ClaimMode, cred: bool) -> SeatClaim<'_> {
        SeatClaim {
            name: "landing",
            session,
            mode,
            proves_credential: cred,
            was_here: false,
        }
    }

    #[test]
    fn a_free_name_is_created_at_epoch_one() {
        let c = claim("s1", ClaimMode::Implicit, false);
        assert_eq!(settle(None, &c, 10), SeatOutcome::Created { epoch: 1 });
    }

    #[test]
    fn the_holder_claiming_again_changes_nothing() {
        let s = seat("s1", 5, POLICY_SAME_USER);
        let c = claim("s1", ClaimMode::Implicit, false);
        assert_eq!(settle(Some(&s), &c, 6), SeatOutcome::Held { epoch: 3 });
    }

    #[test]
    fn a_live_holder_refuses_a_plain_claim_and_is_named() {
        let s = seat("s1", 100, POLICY_SAME_USER);
        let c = claim("s2", ClaimMode::Explicit, false);
        assert_eq!(
            settle(Some(&s), &c, 140),
            SeatOutcome::Refused {
                rule: RULE_HELD,
                holder: "s1".into(),
                seen_ago: 40
            }
        );
    }

    #[test]
    fn a_dead_or_absent_holder_is_displaced_and_the_epoch_goes_up() {
        let dead = seat("s1", 0, POLICY_SAME_USER);
        let c = claim("s2", ClaimMode::Implicit, false);
        let want = SeatOutcome::Taken {
            epoch: 4,
            previous: "s1".into(),
        };
        assert_eq!(settle(Some(&dead), &c, SEAT_LEASE_SECS), want);
        let unheld = seat("", 0, POLICY_SAME_USER);
        assert_eq!(
            settle(Some(&unheld), &c, 1),
            SeatOutcome::Taken {
                epoch: 4,
                previous: String::new()
            }
        );
    }

    #[test]
    fn a_session_that_was_here_and_lost_the_seat_is_superseded_not_refused_as_a_newcomer() {
        let s = seat("s1", 100, POLICY_SAME_USER);
        let c = SeatClaim {
            was_here: true,
            ..claim("s2", ClaimMode::Implicit, false)
        };
        assert!(matches!(
            settle(Some(&s), &c, 101),
            SeatOutcome::Refused {
                rule: RULE_SUPERSEDED,
                ..
            }
        ));
    }

    #[test]
    fn takeover_displaces_a_live_holder() {
        let s = seat("s1", 100, POLICY_SAME_USER);
        let c = claim("s2", ClaimMode::Takeover, false);
        assert_eq!(
            settle(Some(&s), &c, 101),
            SeatOutcome::Taken {
                epoch: 4,
                previous: "s1".into()
            }
        );
    }

    #[test]
    fn a_credentialed_seat_needs_its_credential_even_when_unheld() {
        let s = seat("", 0, POLICY_CREDENTIAL);
        let no = claim("s2", ClaimMode::Takeover, false);
        assert!(matches!(
            settle(Some(&s), &no, 1),
            SeatOutcome::Refused {
                rule: RULE_CREDENTIAL,
                ..
            }
        ));
        let yes = claim("s2", ClaimMode::Takeover, true);
        assert!(matches!(
            settle(Some(&s), &yes, 1),
            SeatOutcome::Taken { epoch: 4, .. }
        ));
    }

    #[test]
    fn an_empty_session_does_not_pass_a_credentialed_released_seat() {
        let s = seat("", 0, POLICY_CREDENTIAL);
        let c = claim("", ClaimMode::Implicit, false);
        assert!(matches!(
            settle(Some(&s), &c, 1),
            SeatOutcome::Refused {
                rule: RULE_CREDENTIAL,
                ..
            }
        ));
    }

    #[test]
    fn a_dynamic_seat_the_parent_released_refuses_every_claim_even_its_old_holder_and_a_takeover() {
        let mut s = seat("", 0, POLICY_SAME_USER);
        s.kind = crate::domain::KIND_DYNAMIC.into();
        s.released = 50;
        for mode in [
            ClaimMode::Implicit,
            ClaimMode::Explicit,
            ClaimMode::Takeover,
        ] {
            assert!(matches!(
                settle(Some(&s), &claim("s1", mode, true), 60),
                SeatOutcome::Refused {
                    rule: crate::domain::RULE_RELEASED,
                    ..
                }
            ));
        }
        // an unreleased dynamic seat is claimed like an unheld one
        s.released = 0;
        assert!(matches!(
            settle(Some(&s), &claim("s1", ClaimMode::Implicit, false), 60),
            SeatOutcome::Taken { epoch: 4, .. }
        ));
    }

    #[test]
    fn a_session_id_is_short_and_made_of_a_fixed_printable_alphabet() {
        for ok in ["s1", "bb9dd9ab-1c2d", "a.b_c:d-e", &"a".repeat(128)] {
            assert!(valid_session_id(ok), "{ok}");
        }
        for bad in [
            "",
            "a b",
            "a\nb",
            "a\"b",
            "caf\u{e9}",
            "a,b",
            &"a".repeat(129),
        ] {
            assert!(!valid_session_id(bad), "{bad:?}");
        }
    }
}

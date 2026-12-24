//! How a claim's holder is doing, for `klatch claims` (#3177): the seconds since the holder last ran something in the
//! room, and whether its process is known to be gone (`--probe`, the same probe as `who --probe`). A waiter that
//! sees "holder session ended" stops sleeping out a lease. Read only and content-free: names and seconds.
use super::{Claim, MemberInfo, NEVER_SEEN};

/// A holder not seen for this long is named on its claim row; a recently seen one adds nothing to the row.
pub const STALE_HOLDER_SECS: i64 = 120;

/// What is known about the holder of one claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Holder {
    /// Seconds since the holder last ran something in the room; none when it never has or is not a member.
    pub seen_ago: Option<i64>,
    /// The holder's process is known to be gone (only ever true with a probe).
    pub ended: bool,
}

/// The state of `owner` among `members`, with the members whose process the probe found gone.
pub fn holder_of(members: &[MemberInfo], exited: &[String], owner: &str, now: i64) -> Holder {
    let seen_ago = members
        .iter()
        .find(|m| m.name == owner && m.last_seen != NEVER_SEEN)
        .map(|m| super::secs_between(now, m.last_seen));
    Holder {
        seen_ago,
        ended: exited.iter().any(|e| e == owner),
    }
}

impl Claim {
    /// The `klatch claims` row, then, as one more tab separated field, what is known about a holder that has ended or
    /// has not been seen for [`STALE_HOLDER_SECS`].
    pub fn row_with_holder(&self, now: i64, holder: &Holder) -> String {
        let note = if holder.ended {
            "\tholder session ended".to_string()
        } else {
            match holder.seen_ago {
                Some(s) if s >= STALE_HOLDER_SECS => format!("\tholder last seen {s}s ago"),
                _ => String::new(),
            }
        };
        format!("{}{note}", self.row(now))
    }

    /// The JSON row, with `holder_seen_s` (a number or null) and `holder_ended` added.
    pub fn json_row_with_holder(&self, now: i64, holder: &Holder) -> String {
        let seen = holder
            .seen_ago
            .map_or("null".to_string(), |s| s.to_string());
        let row = self.json_row(now);
        let body = row.strip_suffix('}').unwrap_or(&row);
        format!(
            "{body},\"holder_seen_s\":{seen},\"holder_ended\":{}}}",
            holder.ended
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, last_seen: i64) -> MemberInfo {
        MemberInfo {
            status_ts: 0,
            name: name.into(),
            joined: 1,
            last_seen,
            status: None,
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

    fn claim() -> Claim {
        Claim {
            path: "cell".into(),
            owner: "c".into(),
            reason: "index map".into(),
            expires: 1_300,
            scope: String::new(),
            since: 0,
        }
    }

    #[test]
    fn a_holder_is_read_from_its_last_seen_and_the_exited_list() {
        let ms = [member("a", 990), member("c", 700), member("n", NEVER_SEEN)];
        let h = holder_of(&ms, &[], "c", 1_000);
        assert_eq!(
            h,
            Holder {
                seen_ago: Some(300),
                ended: false
            }
        );
        let h = holder_of(&ms, &["c".to_string()], "c", 1_000);
        assert!(h.ended && h.seen_ago == Some(300));
        assert_eq!(holder_of(&ms, &[], "n", 1_000).seen_ago, None);
        assert_eq!(holder_of(&ms, &[], "nobody", 1_000), Holder::default());
    }

    #[test]
    fn a_recently_seen_holder_adds_nothing_to_the_row() {
        let c = claim();
        let h = Holder {
            seen_ago: Some(STALE_HOLDER_SECS - 1),
            ended: false,
        };
        assert_eq!(c.row_with_holder(1_000, &h), c.row(1_000));
        assert_eq!(c.row_with_holder(1_000, &Holder::default()), c.row(1_000));
    }

    #[test]
    fn a_holder_not_seen_for_a_while_is_named_in_a_last_field() {
        let c = claim();
        let h = Holder {
            seen_ago: Some(300),
            ended: false,
        };
        let row = c.row_with_holder(1_000, &h);
        assert_eq!(row, format!("{}\tholder last seen 300s ago", c.row(1_000)));
    }

    #[test]
    fn an_ended_holder_says_so_whatever_its_last_seen() {
        let c = claim();
        let h = Holder {
            seen_ago: Some(5),
            ended: true,
        };
        assert_eq!(
            c.row_with_holder(1_000, &h),
            format!("{}\tholder session ended", c.row(1_000))
        );
    }

    #[test]
    fn the_json_row_always_carries_the_holder_fields() {
        let c = claim();
        let seen = c.json_row_with_holder(
            1_000,
            &Holder {
                seen_ago: Some(300),
                ended: true,
            },
        );
        assert!(
            seen.ends_with(",\"holder_seen_s\":300,\"holder_ended\":true}"),
            "{seen}"
        );
        let none = c.json_row_with_holder(1_000, &Holder::default());
        assert!(
            none.ends_with(",\"holder_seen_s\":null,\"holder_ended\":false}"),
            "{none}"
        );
        assert!(
            none.starts_with(c.json_row(1_000).trim_end_matches('}')),
            "{none}"
        );
    }
}

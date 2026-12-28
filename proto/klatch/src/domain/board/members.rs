//! Members on the board and in `who`: status, place, liveness, and the notes an asker or poster is shown about who
//! can be reached.

use super::{BOARD_LIST_LIMIT, Board, Now, more, section};
use crate::domain::hook::clip;
use crate::domain::text::whole_pieces;
use crate::domain::{
    MemberInfo, MemberKind, MemberPlace, Message, Parked, body_flat, body_pieces, flat,
    last_seen_phrase,
};

/// A member not seen for this long is counted on the board, not listed (a member with a machine status gets
/// `MEMBER_RETENTION_SECS` instead, #2770).
pub const MEMBER_ACTIVE_SECS: i64 = 600;
/// Members not seen for this long are removed when a session starts (their messages stay).
pub const MEMBER_RETENTION_SECS: i64 = 86_400;
/// A message starting with this text sets its sender's status.
pub const STATUS_PREFIX: &str = "status:";
/// The latest status a member announced (`status: <text>`), with the text after the prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberStatus {
    pub member: String,
    pub status: String,
}

/// A room member as the board shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardMember {
    pub name: String,
    pub last_seen: i64,
    /// The member's latest announced status text, if it ever announced one.
    pub status: Option<String>,
    /// When the status was set; 0 when unknown (#260).
    pub status_ts: i64,
    /// The member whose session started this one, if known.
    pub parent: Option<String>,
    /// A declared long wait that still holds.
    pub parked: Option<Parked>,
    /// What sort of member this is (item 103), if known.
    pub kind: Option<MemberKind>,
    /// Where the member was observed (#181), for display only.
    pub place: Option<MemberPlace>,
    /// Admitted in flag mode of a room-require (#878), so its harness lacks a capability the room asked for.
    pub advisory: bool,
    /// How much identity evidence klatch holds for the member (#1410); display only.
    pub evidence: crate::domain::EvidenceLevel,
    /// The harness read from the registry record of the member's session (#1561); display only, `None` when unknown.
    pub harness_shown: Option<String>,
    /// The harness a launcher declared for a local worker (#880); display only, labelled `declared`, never evidence.
    pub declared_harness: Option<String>,
    /// The seat the member name is (#2771): its kind and holder, for display only. `None` for an ephemeral name (no seat).
    pub seat: Option<crate::domain::SeatShown>,
}

/// The last component of a directory path, at most 40 characters, or `None` when there is none (the root, empty).
/// This is all of a directory that `who` and the board show.
pub fn short_dir_name(dir: &str) -> Option<String> {
    let name = dir.trim_end_matches('/').rsplit('/').next()?;
    (!name.is_empty()).then(|| name.chars().take(40).collect())
}

/// The fixed marker `who` and the board show when a member's declared scope names another repository than the one it
/// runs in (#894).
pub const SCOPE_MISMATCH_MARK: &str = "scope!=repo";

/// ` repo: ..., dir: ...` pieces of a member's place, tab separated, empty when it has none.
pub(super) fn place_parts(place: Option<&MemberPlace>) -> Vec<String> {
    let Some(p) = place else { return Vec::new() };
    let mut parts = Vec::new();
    if let Some(r) = &p.repository {
        parts.push(format!("repo: {}", body_flat(r)));
    }
    if let Some(d) = &p.directory {
        parts.push(format!("dir: {}", body_flat(d)));
    }
    if p.scope_differs {
        parts.push(SCOPE_MISMATCH_MARK.to_string());
    }
    parts
}

/// `klatch who` as text: each member with last seen and status. Unless `all`, members not seen for
/// `MEMBER_ACTIVE_SECS` are counted in one line instead of listed, as on the board.
pub fn render_who(members: &[MemberInfo], now: i64, all: bool) -> String {
    render_who_probed(members, now, all, &[])
}

/// `render_who`, marking each member named in `exited` (the liveness probe found its session's process gone,
/// `who --probe`, #3010) with `process: exited` right after the liveness note, ahead of any text a member wrote.
pub fn render_who_probed(members: &[MemberInfo], now: i64, all: bool, exited: &[String]) -> String {
    let now = Now(now);
    let mut out = String::new();
    let mut gone = 0;
    for m in members {
        if !all && is_stale(m, now) {
            gone += 1;
            continue;
        }
        out.push_str(&who_line(m, now, exited.contains(&m.name)));
        out.push('\n');
    }
    match gone {
        0 => {}
        1 => out.push_str("1 other not seen for over 10 minutes (who --all lists them)\n"),
        n => out.push_str(&format!(
            "{n} others not seen for over 10 minutes (who --all lists them)\n"
        )),
    }
    out
}

/// `klatch who --json` (#3097): one line of JSON per member, the fields of the text line, named. The same members are
/// listed as in the text form (a member not seen for over its window is left out unless `all`), without the closing
/// count line. Typed text is escaped as the text form escapes it first, then as JSON text.
pub fn render_who_json(members: &[MemberInfo], now: i64, all: bool, exited: &[String]) -> String {
    use crate::domain::hook::Escaped;
    let text = |s: &str| format!("{}", Escaped(s));
    let opt = |s: Option<String>| s.map_or("null".to_string(), |s| format!("\"{}\"", text(&s)));
    let n = Now(now);
    let mut out = String::new();
    for m in members {
        if !all && is_stale(m, n) {
            continue;
        }
        let place = m.place.as_ref();
        out.push_str(&format!(
            "{{\"name\":\"{}\",\"last_seen\":{},\"seconds_since_seen\":{},\"exited\":{},\"parent\":{},\"kind\":{},\"status\":{},\"status_set\":{},\"parked\":{},\"repo\":{},\"dir\":{},\"advisory\":{},\"mode\":{},\"harness\":{},\"harness_declared\":{},\"evidence\":\"{}\"}}\n",
            text(&flat(&m.name)),
            m.last_seen,
            crate::domain::secs_between(now, m.last_seen),
            exited.contains(&m.name),
            opt(m.parent.as_deref().map(flat)),
            opt(m.kind.map(|k| k.word().to_string())),
            opt(m.status.as_deref().map(body_flat)),
            m.status_ts,
            opt(m
                .parked
                .as_ref()
                .filter(|p| p.holds(now))
                .map(|p| body_flat(&p.phrase(now)))),
            opt(place.and_then(|p| p.repository.as_deref()).map(body_flat)),
            opt(place.and_then(|p| p.directory.as_deref()).map(body_flat)),
            m.advisory,
            opt(m.mode.as_deref().map(flat)),
            opt(harness_text(m.harness_shown.as_deref())),
            opt(harness_text(m.declared_harness.as_deref())),
            m.evidence.unless_ended(exited.contains(&m.name)).word()
        ));
    }
    out
}

/// The most characters of a harness shown (#1561): the words klatch supplies are far shorter, so this only bounds text
/// that is not one of them.
const HARNESS_SHOWN_CHARS: usize = 24;

/// The harness as shown: one line, escaped as a message body is (#2352), at most `HARNESS_SHOWN_CHARS` characters (an
/// escape is kept whole or dropped), or `None` when there is nothing to show (unknown, or nothing left after
/// flattening). Display only (#1561).
fn harness_text(harness: Option<&str>) -> Option<String> {
    let pieces = body_pieces(flat(harness?).trim());
    let (shown, _) = whole_pieces(pieces, HARNESS_SHOWN_CHARS);
    (!shown.is_empty()).then_some(shown)
}

/// Not seen for over the member's window and not holding a park. The window is `MEMBER_ACTIVE_SECS`, except for a
/// member whose status is a machine one (`working (auto)`, `idle (auto)`, `parked (auto)`, #1403): it stopped firing
/// hooks because its turn ended, not because it left, so it stays listed until `MEMBER_RETENTION_SECS`, the point
/// where the session-start housekeeping removes it (#2770). `done session ended` is not one of them.
fn is_stale(m: &MemberInfo, now: Now) -> bool {
    is_quiet(m.status.as_deref(), m.last_seen, now.0) && !holds_park(m.parked.as_ref(), now)
}

/// Whether a member last seen at `last_seen` with `status` has been silent past its window (see `is_stale`); a
/// parked member is the caller's to except.
pub fn is_quiet(status: Option<&str>, last_seen: i64, now: i64) -> bool {
    let window = if status.is_some_and(crate::domain::is_machine_status) {
        MEMBER_RETENTION_SECS
    } else {
        MEMBER_ACTIVE_SECS
    };
    now - last_seen > window
}

/// One member's `who` line, without the trailing newline.
fn who_line(m: &MemberInfo, now: Now, exited: bool) -> String {
    let mut out = format!(
        "{}\t{} (liveness, not progress)",
        flat(&m.name),
        last_seen_phrase(m.last_seen, now.0)
    );
    if exited {
        out.push_str("\tprocess: exited");
    }
    if let Some(parent) = &m.parent {
        out.push_str(&format!("\tchild of {}", flat(parent)));
    }
    if let Some(kind) = m.kind {
        out.push_str(&format!("\tkind: {}", kind.word()));
    }
    if let Some(seat) = &m.seat {
        out.push_str(&format!("\tseat: {}", crate::domain::seat_phrase(seat)));
    }
    for part in place_parts(m.place.as_ref()) {
        out.push_str(&format!("\t{part}"));
    }
    if let Some(status) = &m.status {
        out.push_str(&format!(
            "\tstatus: {}",
            status_with_age(&body_flat(status), m.status_ts, now.0)
        ));
    }
    if let Some(p) = m.parked.as_ref().filter(|p| p.holds(now.0)) {
        out.push_str(&format!("\t{}", body_flat(&p.phrase(now.0))));
    }
    // a live wake watcher touches presence every few seconds: an idle session last seen minutes ago has none (#2777)
    if m.status.as_deref() == Some("idle (auto)")
        && m.last_seen != crate::domain::NEVER_SEEN
        && crate::domain::secs_between(now.0, m.last_seen) > crate::domain::QUIET_SECS
    {
        out.push_str("\tnot watching: idle, so a post waits for its next prompt or start");
    }
    if m.advisory {
        out.push_str("\tadvisory: harness lacks a capability this room asked for");
    }
    // No mode proves a wake route: klatch sends no push, and records no hook another session installed (#2324).
    out.push_str(&format!(
        "\tmode: {} (wake: not verified)",
        m.mode.as_deref().map_or("unknown".into(), flat)
    ));
    if let Some(harness) = harness_text(m.harness_shown.as_deref()) {
        out.push_str(&format!("\tharness: {harness}"));
    }
    // #880: the launcher's word, never shown as the plain `harness:` label
    if let Some(declared) = harness_text(m.declared_harness.as_deref()) {
        out.push_str(&format!("\tharness declared by credential: {declared}"));
    }
    out.push_str(&format!(
        "\tevidence: {}",
        m.evidence.unless_ended(exited).word()
    ));
    out
}

/// How long ago, in the largest whole unit: `59s`, `12m`, `3h`, `2d`.
pub fn age_phrase(secs: i64) -> String {
    let secs = secs.max(0);
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86_400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}

/// An age for a reader (#2846): `30s`, `12m`, `5h 3m`, `2d 18h`; the two largest units, never raw seconds.
pub fn age_hm(secs: i64) -> String {
    let secs = secs.max(0);
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86_400 => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
        _ => format!("{}d {}h", secs / 86_400, secs % 86_400 / 3600),
    }
}

/// A status with the time since it was set, `done (12m ago)`; the text alone when the time is unknown (0).
pub fn status_with_age(status: &str, set_at: i64, now: i64) -> String {
    if set_at > 0 {
        format!("{status} ({} ago)", age_phrase(now - set_at))
    } else {
        status.to_string()
    }
}

/// A parked member whose return time has not come stays listed however long since it was seen.
fn holds_park(parked: Option<&Parked>, now: Now) -> bool {
    parked.is_some_and(|p| p.holds(now.0))
}

/// The `members:` section.
pub(super) fn render(board: &Board, now: Now, out: &mut String) {
    section(out, "members:", None);
    for m in board.members.iter().take(BOARD_LIST_LIMIT) {
        let status = m
            .status
            .as_deref()
            .map(|s| {
                format!(
                    ", status: {}",
                    clip(&status_with_age(s, m.status_ts, now.0))
                )
            })
            .unwrap_or_default();
        let parked = m
            .parked
            .as_ref()
            .filter(|p| p.holds(now.0))
            .map(|p| format!(", {}", clip(&p.phrase(now.0))))
            .unwrap_or_default();
        let parent = m
            .parent
            .as_deref()
            .map(|p| format!(", child of {}", flat(p)))
            .unwrap_or_default();
        let kind = m
            .kind
            .map(|k| format!(", kind: {}", k.word()))
            .unwrap_or_default();
        let seat = m
            .seat
            .as_ref()
            .map(|s| format!(", seat: {}", crate::domain::seat_phrase(s)))
            .unwrap_or_default();
        let place: String = place_parts(m.place.as_ref())
            .iter()
            .map(|p| format!(", {p}"))
            .collect();
        let advisory = if m.advisory {
            ", advisory (harness lacks a capability this room asked for)"
        } else {
            ""
        };
        let harness = harness_text(m.harness_shown.as_deref())
            .map(|h| format!(", harness: {h}"))
            .unwrap_or_default();
        let declared = harness_text(m.declared_harness.as_deref())
            .map(|h| format!(", harness declared by credential: {h}"))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {} {}{parent}{kind}{seat}{place}{status}{parked}{advisory}{harness}{declared}, evidence: {}\n",
            flat(&m.name),
            last_seen_phrase(m.last_seen, now.0),
            m.evidence.word()
        ));
    }
    more(out, board.members.len(), "members");
    match board.stale_members {
        0 => {}
        1 => out.push_str("  1 other not seen for over 10 minutes\n"),
        n => out.push_str(&format!("  {n} others not seen for over 10 minutes\n")),
    }
}

/// The text after `status:` in a status message, trimmed.
pub(super) fn status_text(body: &str) -> Option<&str> {
    body.strip_prefix(STATUS_PREFIX).map(str::trim)
}

/// Each member's latest announced status, in order of the member's first status message.
pub fn statuses(messages: &[Message]) -> Vec<MemberStatus> {
    let mut ordered: Vec<&Message> = messages.iter().collect();
    ordered.sort_by_key(|m| m.seq);
    let mut out: Vec<MemberStatus> = Vec::new();
    for m in ordered {
        let Some(text) = status_text(&m.body) else {
            continue;
        };
        match out.iter_mut().find(|s| s.member == m.sender) {
            Some(slot) => slot.status = text.to_string(),
            None => out.push(MemberStatus {
                member: m.sender.clone(),
                status: text.to_string(),
            }),
        }
    }
    out
}

/// What an asker should be told right after posting an ask: whether anyone could be reading it (#224). Option A of
/// the ticket made automatic, because the asker that did not check waited minutes for a helper that had left. A
/// member counts as reachable when it is not the asker, has not said it is done, and was seen within
/// `MEMBER_ACTIVE_SECS` or holds a declared wait. `None` when someone is reachable (the common case prints nothing).
pub fn ask_reach_note(members: &[MemberInfo], me: &str, now: i64) -> Option<String> {
    let reachable = members.iter().filter(|m| m.name != me).any(|m| {
        let done = m.status.as_deref().is_some_and(|s| s.starts_with("done"));
        !done
            && (now - m.last_seen <= MEMBER_ACTIVE_SECS || holds_park(m.parked.as_ref(), Now(now)))
    });
    (!reachable).then(|| {
        "klatch: no other member of this room has been seen in the last 10 minutes (or all said done). Your ask is \
         saved and a helper that joins later sees it at session start, but do not wait on it: run `klatch board` to \
         see who is around, or tell your human what is missing."
            .to_string()
    })
}

/// What the sender of a direct message is told (#2324). klatch records no hook or channel that another session runs,
/// so it claims neither that `to` will be woken nor that it cannot be.
pub fn dm_wake_note(to: &str) -> String {
    format!(
        "klatch: this may not wake {}: klatch cannot tell whether it has the inbox wake (`klatch init --wake-inbox`) or another \
         push route; if it is idle without one, it does not see this until its next prompt or tool call.",
        flat(to)
    )
}

/// What a poster should be told when a member that is present is in a mode where a socket nudge is held and dropped
/// (#677). Whether that session has the wake hook is not known here, so the note says what happens without one
/// (#2324). Names only members seen within `MEMBER_ACTIVE_SECS`, never the poster, and never a member whose mode is
/// merely unknown (that would be noise for every member whose hooks have not run).
pub fn nudge_skipped_note(members: &[MemberInfo], me: &str, now: i64) -> Option<String> {
    let skipped: Vec<String> = members
        .iter()
        .filter(|m| m.name != me && now - m.last_seen <= MEMBER_ACTIVE_SECS)
        .filter(|m| m.mode.as_deref() == Some("bypassPermissions"))
        .map(|m| flat(&m.name))
        .collect();
    (!skipped.is_empty()).then(|| {
        format!(
            "klatch: no socket nudge for {} (permission mode bypassPermissions: Claude Code holds and drops it). \
             klatch cannot tell whether the inbox wake is installed there (`klatch init --wake-inbox`); a member that is idle \
             without one does not see this until its next prompt or tool call.",
            skipped.join(", ")
        )
    })
}

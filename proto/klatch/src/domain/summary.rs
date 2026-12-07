//! The human's one-screen summary (#1414): who is doing what, what is stuck, and the commands to stop it.
//!
//! A pure fold over reads the caller was already allowed to make (`board`, `claims`, `stuck`), so nothing here can
//! reach what those reads refuse. Everything shown is data from other agents: names keep the plain alphabet, text is
//! stripped of control and bidirectional characters and clipped, every section lists a few rows and counts the rest,
//! and the whole text has a line and a byte cap. Message bodies and claim reasons are never printed. The intervention
//! lines are text for the human to copy; nothing here runs them, and a name or room that is not in the plain alphabet
//! gets no command at all, so no copied line can carry a shell word another agent chose.

use crate::domain::{Board, Claim, ClaimWait, NEVER_SEEN, StuckEvent, secs_between, valid_name};

/// The longest a line may be, in characters.
pub const SUMMARY_LINE: usize = 100;
/// The byte cap of the listed rooms (the intervention footer is a fixed size on top).
pub const SUMMARY_MAX_BYTES: usize = 8192;
/// The line cap of the listed rooms.
pub const SUMMARY_MAX_LINES: usize = 60;
/// Rooms listed; the rest are counted.
pub const SUMMARY_READS: usize = 12;
pub const SUMMARY_ROOMS: usize = 4;
const MEMBER_ROWS: usize = 6;
const ASK_ROWS: usize = 4;
const CLAIM_ROWS: usize = 5;
const WAITER_ROWS: usize = 4;
const STUCK_ROWS: usize = 4;
const STATUS_CHARS: usize = 60;
const PATH_CHARS: usize = 48;

/// What the summary reads of one room: its board, its claims and its stuck cases.
pub struct SummaryRoom {
    pub room: String,
    pub board: Board,
    pub claims: Vec<Claim>,
    /// Who waits on a live claim (#1725): names, paths and seconds only.
    pub waiters: Vec<ClaimWait>,
    pub stuck: Vec<StuckEvent>,
}

/// A name in the plain alphabet (letters, digits, dot, dash, underscore), at most 40 characters; anything else is `?`.
pub(super) fn name(s: &str) -> String {
    s.chars()
        .take(40)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '?'
            }
        })
        .collect()
}

/// Text with control characters as spaces and bidirectional and zero-width characters written as `\u{..}` escapes
/// (not dropped: two different paths must not look alike), cut to `max` characters without splitting an escape.
pub(super) fn plain(s: &str, max: usize) -> String {
    cut(crate::domain::safe_pieces(s), max)
}

/// The mark that ends a cut field or row (#1876). It starts with a bare backslash, which an escaped field never holds
/// (every literal backslash is written `\u{5c}`), so a cut text never looks like an uncut one that ends in `..`.
const CUT_MARK: &str = "\\..";

/// `pieces` joined, or cut to `max` characters with `CUT_MARK`; a piece (an escape) is kept whole or dropped.
fn cut(pieces: Vec<String>, max: usize) -> String {
    let width = |p: &String| p.chars().count();
    if pieces.iter().map(width).sum::<usize>() <= max {
        return pieces.concat();
    }
    let (mut out, mut len) = (String::new(), 0);
    for p in &pieces {
        if len + width(p) > max.saturating_sub(CUT_MARK.len()) {
            break;
        }
        out.push_str(p);
        len += width(p);
    }
    out.push_str(CUT_MARK);
    out
}

/// The pieces of a row whose fields are already escaped: an escape the fields wrote (`\u{` hex `}`) stays one piece
/// and is not escaped again, so a typed backslash stays `\u{5c}` and a real ZWNJ stays `\u{200c}` (#1798). Anything
/// a field let through raw is still escaped here: a control character, a hidden one, a bare backslash.
fn row_pieces(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let n = if rest.starts_with(CUT_MARK) {
            CUT_MARK.len()
        } else {
            escape_len(rest).unwrap_or(c.len_utf8())
        };
        if n > c.len_utf8() {
            out.push(rest[..n].to_string());
        } else {
            out.extend(crate::domain::safe_pieces(&rest[..n]));
        }
        rest = &rest[n..];
    }
    out
}

/// The byte length of the `\u{hex}` escape `s` starts with, if it starts with one.
fn escape_len(s: &str) -> Option<usize> {
    let hex = s.strip_prefix("\\u{")?;
    let end = hex.find('}')?;
    (end > 0 && end <= 6 && hex[..end].bytes().all(|b| b.is_ascii_hexdigit())).then_some(end + 4)
}

/// One row, clipped to the line cap.
pub(super) fn row(text: String) -> String {
    format!("  {}\n", cut(row_pieces(&text), SUMMARY_LINE - 2))
}

/// A section heading, its rows (at most `cap`) and a `+N more` line for the rest.
fn section(out: &mut String, heading: &str, rows: Vec<String>, cap: usize) {
    out.push_str(&format!("{}\n", plain(heading, SUMMARY_LINE)));
    if rows.is_empty() {
        out.push_str("  none\n");
    }
    let total = rows.len();
    for r in rows.into_iter().take(cap) {
        out.push_str(&row(format!(" {r}")));
    }
    if total > cap {
        out.push_str(&row(format!(" +{} more", total - cap)));
    }
}

/// `seen 5s ago`, or that the member never was.
fn seen(last_seen: i64, now: i64) -> String {
    match last_seen {
        NEVER_SEEN => "never seen".to_string(),
        then => format!("seen {}s ago", secs_between(now, then)),
    }
}

fn render_room(r: &SummaryRoom, now: i64) -> String {
    let mut out = format!("[{}]\n", name(&r.room));
    let mut members: Vec<_> = r.board.members.iter().collect();
    members.sort_by_key(|m| std::cmp::Reverse(m.last_seen));
    let rows = members
        .iter()
        .map(|m| {
            let status = m.status.as_deref().map_or(String::new(), |s| {
                format!("  status: {}", plain(s, STATUS_CHARS))
            });
            let parked = m
                .parked
                .as_ref()
                .filter(|p| p.holds(now))
                .map_or("", |_| "  parked");
            format!(
                "{}  {}{parked}{status}",
                name(&m.name),
                seen(m.last_seen, now)
            )
        })
        .collect();
    let gone = match r.board.stale_members {
        0 => String::new(),
        n => format!(", {n} not seen for over 10 minutes"),
    };
    section(
        &mut out,
        &format!("members ({} active{gone})", r.board.members.len()),
        rows,
        MEMBER_ROWS,
    );
    let mut asks: Vec<_> = r.board.asks.iter().collect();
    asks.sort_by_key(|a| (a.ts, a.seq));
    let rows = asks
        .iter()
        .map(|a| {
            let state = if a.claimed { "claimed" } else { "unclaimed" };
            format!(
                "#{} {} {state} {}s",
                a.seq,
                name(&a.sender),
                secs_between(now, a.ts)
            )
        })
        .collect();
    section(
        &mut out,
        &format!("open asks ({})", r.board.asks.len()),
        rows,
        ASK_ROWS,
    );
    let (live, lapsed): (Vec<&Claim>, Vec<&Claim>) = r.claims.iter().partition(|c| c.expires > now);
    let rows = live
        .iter()
        .map(|c| {
            format!(
                "{}  {}  {}s left",
                plain(&c.path, PATH_CHARS),
                name(&c.owner),
                c.expires - now
            )
        })
        .collect();
    let lapsed = match lapsed.len() {
        0 => String::new(),
        n => format!(", {n} lapsed not shown"),
    };
    section(
        &mut out,
        &format!("live claims ({}{lapsed})", live.len()),
        rows,
        CLAIM_ROWS,
    );
    let rows = r
        .waiters
        .iter()
        .map(|w| {
            format!(
                "{} waits on {} for {}  (claim {})  {}s",
                name(&w.member),
                name(&w.holder),
                plain(&w.path, PATH_CHARS),
                plain(&w.claim, PATH_CHARS),
                w.waiting_secs
            )
        })
        .collect();
    section(
        &mut out,
        &format!("waiters ({})", r.waiters.len()),
        rows,
        WAITER_ROWS,
    );
    let rows = r.stuck.iter().map(StuckEvent::line).collect();
    section(
        &mut out,
        &format!("stuck ({})", r.stuck.len()),
        rows,
        STUCK_ROWS,
    );
    out
}

/// Whether a claim path is safe to copy into a command line: plain characters only, so no shell or terminal sequence
/// can ride in it (#1725). A path outside this is not printed at all.
fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 200
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/-:@+=,".contains(c))
}

/// One intervention: its explanation on a line of its own, then the command alone on the next, so every command line is
/// complete when copied (a trailing note would break it in every shell). Names go after a `--` (or `--room=`) so a
/// name that starts with a dash cannot be read as an option.
fn step(out: &mut String, why: &str, command: &str) {
    out.push_str(&format!("  - {why}\n    {command}\n"));
}

/// The commands the human can run to step in, for the first things the summary shows. Text only.
fn interventions(rooms: &[SummaryRoom], now: i64) -> String {
    let mut out = String::from(
        "to intervene (copy a command line and run it yourself; admin acts ask for the passphrase; this view runs nothing):\n",
    );
    let mut steps = 0;
    for r in rooms.iter().filter(|r| valid_name(&r.room)) {
        let live = || {
            r.claims
                .iter()
                .filter(|c| c.expires > now && valid_name(&c.owner))
        };
        // the narrow act when a live claim's path is safe to print, else the member's removal (#1725)
        if let Some(c) = live().find(|c| plain_path(&c.path)) {
            step(
                &mut out,
                &format!(
                    "release the claim on {} in {} ({} keeps its other claims and stays in the room)",
                    c.path, r.room, c.owner
                ),
                &format!("klatch admin release-claim -- {} {}", r.room, c.path),
            );
            steps += 1;
        } else if let Some(c) = live().next() {
            step(
                &mut out,
                &format!(
                    "release the claims of {} in {} and refuse it there (undo with admin allow)",
                    c.owner, r.room
                ),
                &format!("klatch admin remove --room={} -- {}", r.room, c.owner),
            );
            steps += 1;
        }
        if let Some(a) = r
            .board
            .asks
            .iter()
            .filter(|a| valid_name(&a.sender))
            .min_by_key(|a| (a.ts, a.seq))
        {
            step(
                &mut out,
                &format!(
                    "close the oldest ask in {} as the human (it posts only a close word, `closed #N unresolved`; a review ask too)",
                    r.room
                ),
                &format!("klatch admin close-ask -- {} {}", r.room, a.seq),
            );
            steps += 1;
        }
        if steps >= 4 {
            break;
        }
    }
    if let Some(r) = rooms.iter().find(|r| valid_name(&r.room)) {
        step(
            &mut out,
            &format!("quiet your own hook in {}", r.room),
            &format!("klatch mute -- {}", r.room),
        );
    }
    step(
        &mut out,
        "stop every room (klatch admin resume starts them again)",
        "klatch admin pause",
    );
    out
}

/// The first lines of `body` within `max_lines` lines and `max_bytes` bytes, and how many lines were left out.
fn cap_listing(body: &str, max_lines: usize, max_bytes: usize) -> (String, usize) {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut out = String::new();
    let mut kept = 0;
    for l in &lines {
        if kept >= max_lines || out.len() + l.len() > max_bytes {
            break;
        }
        out.push_str(l);
        kept += 1;
    }
    (out, lines.len() - kept)
}

/// The rooms to list and the counts of the rest, from the names the caller joined.
pub struct Gathered {
    pub rooms: Vec<SummaryRoom>,
    /// Joined rooms that were not read because the list was already full.
    pub more: usize,
    /// Rooms left out: dms, ask rooms, and rooms whose reads were refused.
    pub not_shown: usize,
}

/// Choose and read the rooms. `read` is the caller's guarded reads for one room.
pub fn gather<E>(
    names: Vec<String>,
    mut read: impl FnMut(&str) -> Result<SummaryRoom, E>,
) -> Gathered {
    let mut g = Gathered {
        rooms: Vec::new(),
        more: 0,
        not_shown: 0,
    };
    let mut reads = 0;
    for name in names {
        let working = name.starts_with(crate::domain::DM_PREFIX) || name.starts_with("ask-");
        if working {
            g.not_shown += 1;
        } else if g.rooms.len() >= SUMMARY_ROOMS || reads >= SUMMARY_READS {
            // the list is full or the read budget is spent: not read, only counted
            g.more += 1;
        } else {
            reads += 1;
            match read(&name) {
                Ok(r) => g.rooms.push(r),
                Err(_) => g.not_shown += 1,
            }
        }
    }
    g
}

/// The summary text. `not_shown` counts rooms the caller could not read or that are private working rooms; they are
/// named nowhere. `now` is the reader's clock.
pub fn render_summary(rooms: &[SummaryRoom], more: usize, not_shown: usize, now: i64) -> String {
    let listed = &rooms[..rooms.len().min(SUMMARY_ROOMS)];
    let more = more + (rooms.len() - listed.len());
    let mut body = String::new();
    for r in listed {
        body.push_str(&render_room(r, now));
    }
    let (mut out, dropped) = cap_listing(&body, SUMMARY_MAX_LINES, SUMMARY_MAX_BYTES);
    if dropped > 0 {
        out.push_str(&format!(
            "  +{dropped} more lines not shown (klatch summary ROOM shows one room)\n"
        ));
    }
    if more > 0 {
        let s = if more == 1 { "" } else { "s" };
        out.push_str(&format!(
            "+{more} more room{s} (klatch summary ROOM shows one)\n"
        ));
    }
    if not_shown > 0 {
        let s = if not_shown == 1 { "" } else { "s" };
        out.push_str(&format!(
            "{not_shown} other room{s} not shown (private, unreadable to you, dms or ask rooms)\n"
        ));
    }
    out.push_str(&interventions(listed, now));
    out
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod tests;

//! Waiting: `wait`, `wake` and the checks a waiting helper runs.

use super::*;

/// `klatch wait` and `klatch wake`.
pub(super) fn run_wait(ctx: &Ctx, cmd: WaitCmd) -> Result<()> {
    let t = ctx.t;
    match cmd {
        WaitCmd::Wait {
            rooms,
            timeout,
            only,
            from,
            peek,
            json,
        } => {
            let global = klatch::domain::WaitFilter {
                only,
                from: from.into_iter().collect(),
            };
            let targets = klatch::domain::resolve_dm_targets(&rooms, ctx.me)
                .map_err(|e| anyhow::anyhow!(e))?;
            check_dm_rooms(t, &rooms, &targets)?;
            let rooms =
                klatch::domain::room_filters(&targets, &global).map_err(|e| anyhow::anyhow!(e))?;
            wait(
                t,
                &WaitArgs {
                    rooms: &rooms,
                    timeout,
                    peek,
                    json,
                    caller: (ctx.me, ctx.now),
                },
            )?
        }
        WaitCmd::Wake { timeout } => wake(t, (ctx.me, timeout))?,
    }
    Ok(())
}

/// A `dm:NAME` that resolved to a room nobody has made yet is refused with the way to make it, not left to wait out
/// its timeout (#1186). The argument is printed through `shown`: only its NAME part was validated, the text after
/// the second colon is whatever was typed.
fn check_dm_rooms(t: &dyn Transport, given: &[String], resolved: &[String]) -> Result<()> {
    for (arg, room) in given.iter().zip(resolved) {
        if arg == room {
            continue;
        }
        let room = room.split(':').next().unwrap_or(room);
        if t.who(room).is_err() {
            return Err(anyhow::Error::msg(no_dm_yet(arg)));
        }
    }
    Ok(())
}

/// The refusal for a `dm:NAME` with no room yet. `arg` is the whole argument as typed, including any text after the
/// name (a filter), which `resolve_dm_targets` does not check; `name` is the part it did validate.
fn no_dm_yet(arg: &str) -> String {
    let name = arg.split(':').nth(1).unwrap_or_default();
    format!(
        "`{}`: no direct messages with {name} yet; start them with `klatch dm {name} TEXT`",
        klatch::domain::shown(arg)
    )
}

/// The longest one `wait` may block, so an agent looks at its own state at least this often.
pub(crate) const MAX_WAIT_SECONDS: u64 = 300;

/// The timeout to use and whether the request had to be clamped.
pub(crate) fn effective_timeout(requested: u64) -> (u64, bool) {
    if requested > MAX_WAIT_SECONDS {
        (MAX_WAIT_SECONDS, true)
    } else {
        (requested, false)
    }
}

/// What one `wait` call was asked: the rooms (each with its wake filter), the timeout, whether it only peeks, and
/// who is waiting and when it started (the caller's own asks are named when it times out, #200).
pub(super) struct WaitArgs<'a> {
    pub(super) rooms: &'a [(String, klatch::domain::WaitFilter)],
    pub(super) timeout: u64,
    pub(super) peek: bool,
    /// `--json` (#3097): rows as JSON objects, no notes.
    pub(super) json: bool,
    pub(super) caller: (&'a str, i64),
}

/// What a wait that timed out adds to the marker: the caller's own asks that have gone unanswered past the bound
/// (#200). A room that cannot be read adds nothing: a note never hides the marker.
pub(super) fn timeout_notes(t: &dyn Transport, a: &WaitArgs, waited: u64) -> Vec<String> {
    let (me, started) = a.caller;
    let now = started + waited as i64;
    a.rooms
        .iter()
        .filter_map(|(room, _)| t.open_asks(room).ok())
        .flat_map(|asks| klatch::domain::give_up_notes(&asks, me, now))
        .collect()
}

/// The stop-waiting notes derived from `room` now (#789), as trailing lines for messages `wait` or `read` just handed
/// over: askers the caller serves that are gone, its own asks past their bound, and (when `cycles`) the ask cycles it is
/// in. Fixed templates, so each line is data about the room, never message text. Nothing is said when `handed` is
/// false, and a room that cannot be read adds nothing, since a note never hides the messages.
pub(super) fn asks_note_lines(
    t: &dyn Transport,
    (me, now): (&str, i64),
    (room, handed): (&str, bool),
    cycles: bool,
) -> Vec<String> {
    if !handed {
        return Vec::new();
    }
    let (Ok(asks), Ok(claims)) = (t.open_asks(room), t.claims(room)) else {
        return Vec::new();
    };
    if asks.is_empty() {
        return Vec::new();
    }
    let served = served_in(t, me, room, now).unwrap_or_default();
    let exited = exited_askers(t, room, &served);
    let members = t.who(room).unwrap_or_default();
    klatch::domain::derived_asks_notes(&klatch::domain::AsksView {
        asks: &asks,
        claims: &claims,
        served: &served,
        members: &members,
        exited: &exited,
        me,
        now,
        with_cycles: cycles,
    })
}

/// The dm help for messages `wait` or `read` just handed over and consumed (#1209), as separate trailing lines: the
/// reply hint when `room` is a dm with `me` in it, or the nudge when these messages complete a long two-member
/// exchange in a room of three or more with no dm yet. The same fixed templates as the hook digest (#1190, #1192):
/// validated names, a count and the room, never message text. A message is handed over once, so each line appears
/// once; a room that cannot be looked at adds nothing, since a note never hides the messages.
pub(super) fn dm_help_lines(
    t: &dyn Transport,
    me: &str,
    room: &str,
    handed: &[klatch::domain::Message],
) -> Vec<String> {
    if handed.is_empty() {
        return Vec::new();
    }
    let Ok(members) = t.who(room) else {
        return Vec::new();
    };
    if room.starts_with(klatch::domain::DM_PREFIX) {
        return dm_reply_line(me, room, &members).into_iter().collect();
    }
    if members.len() < 3 {
        return Vec::new();
    }
    dm_nudge_line(t, (me, room), handed).into_iter().collect()
}

/// The reply hint of a dm room, when the peer can be named.
fn dm_reply_line(me: &str, room: &str, members: &[klatch::domain::MemberInfo]) -> Option<String> {
    use klatch::domain::dm_reply_hint;
    // a dm made by `dm` has exactly its two members; the name alone cannot say it for a hashed room name
    let peer = klatch::domain::dm_peer_in_room(me, room).or_else(|| {
        let others: Vec<_> = members.iter().filter(|m| m.name != me).collect();
        let named = members.iter().any(|m| m.name == me) && others.len() == 1;
        named
            .then(|| others[0].name.clone())
            .filter(|p| klatch::domain::valid_name(p))
    });
    peer.map(|p| format!("klatch: {}", dm_reply_hint(&p)))
}

/// The nudge to move a long two-member exchange of a room into a dm, unless that dm already exists.
fn dm_nudge_line(
    t: &dyn Transport,
    (me, room): (&str, &str),
    handed: &[klatch::domain::Message],
) -> Option<String> {
    use klatch::domain::{dm_nudge, dm_room, move_to_dm_nudge};
    let range = klatch::gateway::HistoryRange {
        since: None,
        last: Some(klatch::domain::DM_NUDGE_WINDOW),
    };
    let history = t.history(room, range).ok()?;
    let rows: Vec<(i64, &str, &str)> = history
        .messages
        .iter()
        .map(|m| (m.seq, m.sender.as_str(), m.body.as_str()))
        .collect();
    let seqs: Vec<i64> = handed.iter().map(|m| m.seq).collect();
    let (peer, n, trigger) = dm_nudge(me, &rows, &seqs)?;
    // a dm between the two that already exists makes the nudge pointless
    if t.who(&dm_room(me, &peer)).is_ok() {
        return None;
    }
    Some(move_to_dm_nudge(&peer, n, room, trigger))
}

/// How many recent messages a waiting helper reads to find the asks it answered (#226).
pub(super) const SERVED_WINDOW: usize = klatch::domain::SERVED_WINDOW;

/// The asks the caller `me` serves in `room`, from its recent messages and its claims. A room that cannot be read
/// serves nothing.
pub(super) fn served_in(
    t: &dyn Transport,
    me: &str,
    room: &str,
    now: i64,
) -> Result<Vec<klatch::domain::Served>> {
    let range = klatch::gateway::HistoryRange {
        since: None,
        last: Some(SERVED_WINDOW),
    };
    let messages = t.history(room, range)?.messages;
    Ok(klatch::domain::served_by(
        &messages,
        (&t.open_asks(room)?, &t.claims(room)?),
        (me, now),
    ))
}

/// The askers among `served` whose process has exited, by the liveness probe (#790, DESIGN item 96). An asker the
/// probe cannot say anything about (no session, an unreadable record, no `ps`) is not in the list: unknown counts
/// as alive.
pub(super) fn exited_askers(
    t: &dyn Transport,
    room: &str,
    served: &[klatch::domain::Served],
) -> Vec<String> {
    let mut exited: Vec<String> = Vec::new();
    for s in served {
        let known = exited.contains(&s.asker);
        if !known && t.process_exited(room, &s.asker).unwrap_or(false) {
            exited.push(s.asker.clone());
        }
    }
    exited
}

/// The askers the caller `me` serves in `room` that are gone, as lines (#226, DESIGN item 89; an exited process
/// is named at once, #790). A room that cannot be read adds nothing.
pub(super) fn gone_askers_in(
    t: &dyn Transport,
    me: &str,
    room: &str,
    now: i64,
) -> Result<Vec<String>> {
    let served = served_in(t, me, room, now)?;
    if served.is_empty() {
        return Ok(Vec::new());
    }
    let exited = exited_askers(t, room, &served);
    Ok(klatch::domain::gone_asker_notes(
        &served,
        &t.who(room)?,
        &exited,
        now,
    ))
}

/// The lines for askers whose process has exited, and only those: the check a waiting helper runs every few
/// seconds (#790). Each served ask is said once (#2379): the room remembers what the helper was told, so a later
/// wait ends early only for news, and the timeout's note keeps naming the rest. Nothing is read but the room and
/// the probe when no asker's process is gone, and a memory that cannot be written ends no wait.
pub(super) fn exited_askers_in(
    t: &dyn Transport,
    me: &str,
    room: &str,
    now: i64,
) -> Result<Vec<String>> {
    let served = served_in(t, me, room, now)?;
    let exited = exited_askers(t, room, &served);
    if exited.is_empty() {
        return Ok(Vec::new());
    }
    let members = t.who(room)?;
    let mut early = klatch::domain::exited_served(&served, &members, &exited, now);
    if early.is_empty() {
        return Ok(Vec::new());
    }
    let asks: Vec<i64> = early.iter().map(|s| s.ask).collect();
    let news = t.first_exit_notices(room, &asks)?;
    early.retain(|s| news.contains(&s.ask));
    Ok(klatch::domain::gone_asker_notes(
        &early, &members, &exited, now,
    ))
}

/// What a wait that timed out adds to the marker: helpers hear of askers that are gone (#226).
pub(super) fn print_gone_askers(t: &dyn Transport, a: &WaitArgs, waited: u64) {
    let (me, started) = a.caller;
    let now = started + waited as i64;
    for (room, _) in a.rooms {
        for note in gone_askers_in(t, me, room, now).unwrap_or_default() {
            println!("{note}");
        }
    }
}

/// How often a waiting helper looks for an asker whose process has exited. Short enough to be seconds, long enough
/// that the table is read a dozen times a minute at most.
pub(super) const EXIT_CHECK_EVERY: Duration = Duration::from_secs(5);

/// When the next look for an exited asker is due: at once, then every `EXIT_CHECK_EVERY`.
pub(super) struct EveryFiveSeconds {
    pub(super) next: Instant,
}

impl EveryFiveSeconds {
    fn starting(at: Instant) -> Self {
        EveryFiveSeconds { next: at }
    }

    /// How long until a look is due (zero when it is).
    fn until_due(&self) -> Duration {
        self.next.saturating_duration_since(Instant::now())
    }

    /// True when a look is due, and then the next one is set.
    fn due(&mut self) -> bool {
        let now = Instant::now();
        let due = now >= self.next;
        if due {
            self.next = now + EXIT_CHECK_EVERY;
        }
        due
    }
}

/// End a wait early when an asker the caller serves has exited and the caller has not been told (#790, #2379): its
/// own marker, then one line per asker. True when it printed, so the wait returns.
pub(super) fn print_exited_askers(t: &dyn Transport, a: &WaitArgs, waited: u64) -> bool {
    let (me, started) = a.caller;
    let now = started + waited as i64;
    let notes: Vec<(&str, Vec<String>)> = a
        .rooms
        .iter()
        .map(|(room, _)| {
            (
                room.as_str(),
                exited_askers_in(t, me, room, now).unwrap_or_default(),
            )
        })
        .filter(|(_, notes)| !notes.is_empty())
        .collect();
    if notes.is_empty() {
        return false;
    }
    let rooms: Vec<&str> = notes.iter().map(|(room, _)| *room).collect();
    println!(
        "[klatch wait: asker-exited room={} after={waited}s]",
        rooms.join(",")
    );
    notes
        .iter()
        .flat_map(|(_, n)| n)
        .for_each(|n| println!("{n}"));
    true
}

/// The marker a wait that timed out prints, then the notes that go with it.
pub(super) fn print_timeout(t: &dyn Transport, a: &WaitArgs, timeout: u64) {
    let names: Vec<&str> = a.rooms.iter().map(|(r, _)| r.as_str()).collect();
    if a.json {
        println!(
            "{{\"timeout\":{timeout},\"rooms\":\"{}\"}}",
            klatch::domain::json_text(&names.join(","))
        );
        return;
    }
    println!(
        "[klatch wait: timeout room={} after={timeout}s]",
        names.join(",")
    );
    for note in timeout_notes(t, a, timeout) {
        println!("{note}");
    }
    print_gone_askers(t, a, timeout);
}

/// Before a wait blocks, tell the caller of any cycle through asks it is part of in the rooms it waits on (#273,
/// DESIGN item 90): a member about to wait for an answer that cannot come learns it now, not after the timeout.
/// A room that cannot be read adds nothing.
pub(super) fn print_ask_cycle_notes(t: &dyn Transport, a: &WaitArgs) {
    let (me, now) = a.caller;
    a.rooms
        .iter()
        .filter_map(|(room, _)| Some((t.open_asks(room).ok()?, t.claims(room).ok()?)))
        .flat_map(|(asks, claims)| klatch::domain::cycle_notes(&asks, &claims, me, now))
        .for_each(|note| println!("{note}"));
}

pub(super) fn wait(t: &dyn Transport, a: &WaitArgs) -> Result<()> {
    if !a.json {
        print_ask_cycle_notes(t, a);
    }
    let (timeout, clamped) = effective_timeout(a.timeout);
    if clamped {
        eprintln!("klatch wait: timeout clamped to {timeout}s (the most one call may wait)");
    }
    let started = Instant::now();
    let deadline = started + Duration::from_secs(timeout);
    let mut exit_check = EveryFiveSeconds::starting(started);
    loop {
        // The token is taken before the poll, so a commit in between is a change the pause sees at once (#616).
        let seen = t.change_token();
        if print_woken(t, a, started.elapsed().as_secs())? {
            return Ok(());
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            print_timeout(t, a, timeout);
            return Ok(());
        }
        if !a.json && exit_check.due() && print_exited_askers(t, a, started.elapsed().as_secs()) {
            return Ok(());
        }
        // Wake on a store change; the old 200 ms poll stays as the fallback for a store with no token. The pause
        // never outlasts the next look for an exited asker (#790).
        klatch::gateway::pause_for_change(
            &|| t.change_token(),
            seen,
            klatch::gateway::WAKE_FALLBACK
                .min(left)
                .min(exit_check.until_due()),
            klatch::gateway::WAKE_TICK,
        );
    }
}

/// How often `wake` looks. Each look refreshes presence, so this is also the heartbeat of an idle session.
pub(super) const WAKE_POLL: Duration = Duration::from_secs(3);

/// The longest `wake` may watch.
pub(super) const MAX_WAKE_SECONDS: u64 = 3600;

/// The claim to be the member's watcher: a file in the store's directory holding the process id of the newest one.
pub(super) struct WakeLock {
    pub(super) path: std::path::PathBuf,
    pub(super) token: String,
}

impl WakeLock {
    fn is_mine(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|t| t == self.token)
    }
}

pub(super) fn wake_lock(me: &str) -> Result<WakeLock> {
    let dir = crate::db_path()?
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let lock = WakeLock {
        path: dir.join(format!("wake-{me}.lock")),
        token: format!("{}-{nanos}", std::process::id()),
    };
    klatch::store::modes::write_private(&lock.path, &lock.token)?;
    Ok(lock)
}

/// Watch the member's rooms for unread messages. The first one ends it with exit 2 and a pointer that carries no
/// message text (the model reads standard error as the reason it woke, and message text is data); it names the senders
/// and the kind of mail, which are validated member names and fixed words; at
/// the timeout it ends quietly with exit 0. It reads nothing: the hook shows the messages as it always does.
pub(super) fn wake(t: &dyn Transport, (me, timeout): (&str, u64)) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(timeout.min(MAX_WAKE_SECONDS));
    // Only the newest watcher of a member stays: each turn starts one, and they must not pile up.
    let lock = wake_lock(me)?;
    loop {
        if !lock.is_mine() {
            return Ok(());
        }
        // the watcher is the one process that is awake while every session is idle, so it also runs the retry ladder of
        // internal delivery tracking (#2769); a failure there never stops a watcher
        let _ = t.retry_due();
        if let Some((room, unread, newest)) = first_unread_room(t)? {
            // The count and newest seq make the text differ each time: Claude Code drops a repeat (#550).
            // Remember what it pointed at, so the same messages never wake the session again (a watcher
            // started again after every turn would otherwise loop on a message nobody read). They stay
            // unread: the hook, `read` and `wait` still show them.
            let pointer = wake_pointer(t, me, (&room, unread, newest))?;
            eprintln!("{pointer}");
            std::process::exit(2);
        }
        if Instant::now() >= deadline {
            return Ok(());
        }
        std::thread::sleep(WAKE_POLL);
    }
}

/// The pointer a wake prints for a room with unread messages; marking it moves the wake cursor past what it points at.
fn wake_pointer(
    t: &dyn Transport,
    me: &str,
    (room, unread, newest): (&str, usize, i64),
) -> Result<String> {
    // What the view holds back is counted first: marking moves the wake cursor past it.
    let outside = t.outside_view(room).ok().flatten();
    // who and why, read before the mark moves the wake cursor; a failure gives the plain pointer
    let why = t.wake_why(room).unwrap_or_default();
    t.wake_mark(room)?;
    let mut pointer = klatch::member::wake_pointer_why(Some(me), room, unread, newest, &why);
    if let Some((n, last)) = outside {
        pointer.push(' ');
        pointer.push_str(&klatch::domain::outside_view_line(room, n, last));
        pointer.push('.');
    }
    Ok(pointer)
}

/// The first of the member's rooms with unread messages, with its unread count and newest seq.
pub(super) fn first_unread_room(t: &dyn Transport) -> Result<Option<(String, usize, i64)>> {
    for room in t.rooms()? {
        let (unread, newest) = summary_or_trace(&room, t.wake_summary(&room), &mut |line| {
            eprintln!("{line}");
        });
        if unread > 0 {
            return Ok(Some((room, unread, newest)));
        }
    }
    Ok(None)
}

/// A room whose summary failed counts as nothing unread, but says so (#2849): a swallowed error looked exactly like
/// a DM that never arrived. The line names the room and the error, never message text.
fn summary_or_trace(
    room: &str,
    summary: std::result::Result<(usize, i64), klatch::domain::Error>,
    trace: &mut dyn FnMut(String),
) -> (usize, i64) {
    summary.unwrap_or_else(|e| {
        trace(format!(
            "klatch wake: could not count unread in {room}: {e}"
        ));
        (0, 0)
    })
}

#[cfg(test)]
mod wait_tests {
    use super::*;

    #[test]
    fn a_failing_room_summary_is_traced_with_the_room_name_and_counts_as_nothing() {
        let mut lines = Vec::new();
        let got = summary_or_trace(
            "dm.alice.bob",
            Err(klatch::domain::Error::Invalid("store busy".into())),
            &mut |l| lines.push(l),
        );
        assert_eq!(got, (0, 0));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("dm.alice.bob") && lines[0].contains("store busy"));
        let ok = summary_or_trace("r", Ok((2, 7)), &mut |l| lines.push(l));
        assert_eq!((ok, lines.len()), ((2, 7), 1));
    }

    #[test]
    fn the_exit_check_is_due_at_once_and_then_not_again_until_its_interval_passes() {
        let mut check = EveryFiveSeconds::starting(Instant::now());
        assert!(check.due(), "the first look is at the start of the wait");
        assert!(!check.due(), "and the next one waits for the interval");
        check.next = Instant::now();
        assert!(check.due(), "once the interval has passed it is due again");
    }

    #[test]
    fn the_timeout_is_capped_at_300_seconds_and_says_when_it_was_clamped() {
        assert_eq!(effective_timeout(60), (60, false));
        assert_eq!(effective_timeout(300), (300, false));
        assert_eq!(effective_timeout(301), (300, true));
        assert_eq!(effective_timeout(u64::MAX), (300, true));
        assert_eq!(effective_timeout(0), (0, false));
    }
}

#[cfg(test)]
mod echo_tests {
    use super::*;

    /// #1776: `resolve_dm_targets` checks only the NAME of `dm:NAME:filter`; the filter text reaches the refusal.
    #[test]
    fn a_dm_refusal_echoes_the_whole_argument_escaped() {
        let e = no_dm_yet("dm:bob:\u{1b}]0;PWN\u{7}\u{1b}[2J\u{202e}\u{200b}");
        assert!(e.contains("\\u{1b}"), "{e}");
        assert!(
            !e.chars().any(|c| c.is_control()) && !e.contains(['\u{202e}', '\u{200b}']),
            "{e:?}"
        );
    }
}

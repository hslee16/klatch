//! Work commands: claims, scopes and the board.

use super::*;

/// Claims, scopes and the board: the commands about who is working on what.
pub(super) fn run_work(ctx: &Ctx, cmd: WorkCmd) -> Result<()> {
    let t = ctx.t;
    match cmd {
        WorkCmd::Claim {
            room,
            path,
            more,
            ttl,
            reason,
            shared,
            anchor,
        } => claim(
            ctx,
            &ClaimArgs {
                room,
                path: claim_target(path, &more)?,
                reason,
                ttl,
                shared,
                anchor,
            },
        )?,
        WorkCmd::Scope { scope } => scope_cmd(t, scope)?,
        WorkCmd::Role => println!("{}", t.my_role()?.as_deref().unwrap_or("none")),
        WorkCmd::Release {
            room,
            path: Some(path),
            all: false,
            note,
        } => release(t, &room, &path, note.as_deref())?,
        WorkCmd::Release { room, note, .. } => release_all(ctx, &room, note.as_deref())?,
        WorkCmd::Cross { room, seq, to } => {
            let id = t.request_crossing(&room, seq, &to)?;
            println!("crossing {id} queued: {room}#{seq} to {to}, waiting for a verdict");
        }
        WorkCmd::Crossings { limit } => crossings(ctx, limit)?,
        WorkCmd::Board { room, all } => for_rooms(t, room, |room| {
            let board = t.board(room)?;
            print!(
                "{}",
                if all {
                    render_board_all(&board, ctx.now)
                } else {
                    render_board(&board, ctx.now)
                }
            );
            Ok(())
        })?,
        WorkCmd::Card { room, member } => card(ctx, &room, member.as_deref())?,
        WorkCmd::Asks { room, json } => for_rooms(t, room, |room| asks(ctx, room, json))?,
        WorkCmd::Questions { room, all } => {
            for_rooms(t, room, |room| super::questions::questions(ctx, room, all))?
        }
        WorkCmd::Summary { room, with_main } => summary(ctx, room, with_main.as_deref())?,
        WorkCmd::Stuck { room } => for_rooms(t, room, |room| {
            for e in t.stuck(room)? {
                println!("{}", e.line());
            }
            Ok(())
        })?,
        WorkCmd::CouldAnswer { room, ask, member } => {
            could_answer(ctx, &room, ask, member.as_deref())?
        }
        WorkCmd::Tasks { room } => {
            for task in t.board(&room)?.tasks {
                println!("{}", task.line(ctx.now, true));
            }
        }
        WorkCmd::Claims {
            room,
            json,
            mine,
            probe,
        } => for_rooms(t, room, |room| claims(ctx, room, (json, mine, probe)))?,
        WorkCmd::Refusals { limit } => my_refusals(ctx, limit)?,
        WorkCmd::Stats {
            room,
            check: true,
            rules,
            ..
        } => super::stats_check::run(ctx, room, rules),
        WorkCmd::Stats { room, me, json, .. } => super::self_stats::run(ctx, room, me, json)?,
        WorkCmd::WaitPart {
            room,
            part,
            timeout,
        } => super::wait_part::run(ctx, &room, part, timeout)?,
        WorkCmd::GoalPath { room, goal } => {
            let times = t.board(&room)?.goal_times;
            let Some(g) = times.iter().find(|g| g.seq == goal) else {
                bail!("no goal with that number in this room; `klatch board` lists the goals");
            };
            match klatch::domain::critical_path(g) {
                Some(report) => print!("{}", klatch::domain::render_path(&report)),
                None => println!("no part of goal #{goal} is done yet"),
            }
        }
        WorkCmd::GoalCheck { room, goal } => {
            let goals = t.board(&room)?.goals;
            let Some(g) = goals.iter().find(|g| g.seq == goal) else {
                bail!("no open goal with that number in this room; `klatch board` lists the goals");
            };
            for warning in klatch::domain::lint_goal(g, &t.claims(&room)?) {
                println!("{warning}");
            }
        }
    }
    Ok(())
}

/// The caller's own crossings, one line each.
fn crossings(ctx: &Ctx, limit: usize) -> Result<()> {
    let list = ctx.t.my_crossings(limit)?;
    if list.is_empty() {
        println!("no crossings asked for by {}", ctx.me);
    }
    for c in list {
        println!(
            "{}\t{}#{} to {}\t{}\t{}",
            c.id,
            flat(&c.room),
            c.seq,
            flat(&c.to_room),
            c.state,
            c.why
        );
    }
    Ok(())
}

/// Whether a member could answer an ask: yes, or no with what blocks it.
fn could_answer(ctx: &Ctx, room: &str, ask: i64, member: Option<&str>) -> Result<()> {
    let c = ctx.t.could_answer(room, member.unwrap_or(ctx.me), ask)?;
    if c.could() {
        println!("yes");
    } else {
        println!("no");
        for b in &c.blockers {
            println!("{}: {}", b.rule, flat(&b.reason));
        }
    }
    // what the ask points at (#1318); no verdict depends on it
    for line in klatch::domain::ref_lines(&c.refs, false) {
        println!("{line}");
    }
    Ok(())
}

/// What `klatch claim` was asked.
pub(super) struct ClaimArgs {
    pub(super) room: String,
    pub(super) path: String,
    pub(super) reason: String,
    pub(super) ttl: Option<i64>,
    pub(super) shared: bool,
    pub(super) anchor: Option<String>,
}

/// Nouns that are never a target on their own: `claim lobby ticket #602` reaches us as just `ticket` because the
/// shell drops the comment, and would conflict every worker on the word (#610).
pub(super) const BARE_NOUNS: [&str; 6] = klatch::domain::WORK_ITEM_NOUNS;

/// The one target of a claim. Extra words and a bare noun are refused (never truncated, never joined: a joined
/// "ticket 602" would still not match another member's `ticket:602`) with the form that works.
pub(crate) fn claim_target(path: String, more: &[String]) -> Result<String> {
    let noun = path.to_lowercase();
    if !more.is_empty() || BARE_NOUNS.contains(&noun.as_str()) {
        let words = std::iter::once(path.as_str())
            .chain(more.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        bail!(
            "a claim names one target, and `{}` is more than one word or only a noun. Write it as one word, like `ticket:602`, or quote a path that has spaces: `\"my dir/file.md\"`. (A `#` starts a shell comment, so `ticket #602` is just `ticket`.)",
            klatch::domain::shown(words)
        );
    }
    Ok(path)
}

pub(super) fn claim(ctx: &Ctx, a: &ClaimArgs) -> Result<()> {
    let (room, path) = (a.room.as_str(), a.path.as_str());
    // the default lease of an `ask:` claim is the room's setting (#242)
    let ttl = ctx.t.claim_ttl(room, path, a.ttl)?;
    // what the last holder said it changed, read before this claim so it is the earlier holder's
    let earlier = ctx.t.last_release(room, path).ok().flatten();
    let reason = text_words(std::slice::from_ref(&a.reason))?;
    let mut spec = ClaimSpec::new(path, ttl, &reason).shared(a.shared);
    if let Some(anchor) = a.anchor.as_deref() {
        spec = spec.anchored(anchor);
    }
    ctx.t.claim(room, &spec)?;
    println!("{}", claimed_line(path, ttl));
    if let Some(n) = earlier.filter(|n| n.owner != ctx.me) {
        println!("{}", last_release_line(&n, ctx.now));
    }
    super::never_read::mail_note(ctx.t, room);
    Ok(())
}

/// The line `klatch claim` prints when the claim is granted. The path is typed text, so it is shown escaped (#1798).
fn claimed_line(path: &str, ttl: i64) -> String {
    format!(
        "claimed {} for {ttl}s (advisory)",
        klatch::domain::safe_line(path)
    )
}

/// The line `klatch release` prints. The path is typed text, so it is shown escaped (#1798).
pub(super) fn released_line(path: &str) -> String {
    format!("released {}", klatch::domain::safe_line(path))
}

/// The line `klatch claim` prints when another member released the path before: the note is theirs, so it is escaped.
fn last_release_line(n: &klatch::domain::ReleaseNote, now: i64) -> String {
    format!(
        "last released by {} {}s ago: {} (re-read it before you edit)",
        klatch::domain::safe_line(&n.owner),
        klatch::domain::secs_between(now, n.ts),
        klatch::domain::safe_line(&n.note)
    )
}

pub(super) fn scope_cmd(t: &dyn Transport, scope: Option<String>) -> Result<()> {
    match scope {
        Some(s) => {
            t.set_scope(&s)?;
            println!("scope set to {s}");
        }
        None => match t.scope()? {
            Some(s) => println!("{s}"),
            None => println!("no scope (set one with `klatch scope <name>`)"),
        },
    }
    Ok(())
}

/// `klatch card ROOM [MEMBER]`: one member's card (#251). A member that is not on the board has no card, said in
/// words and as a failure so a script can tell.
pub(super) fn card(ctx: &Ctx, room: &str, member: Option<&str>) -> Result<()> {
    let name = member.unwrap_or(ctx.me);
    match ctx.t.member_card(room, name)? {
        Some(card) => {
            print!("{}", klatch::domain::render_card(&card, room, ctx.now));
            Ok(())
        }
        None => Err(anyhow::Error::msg(no_card(name, room))),
    }
}

pub(super) fn asks(ctx: &Ctx, room: &str, json: bool) -> Result<()> {
    let open = ctx.t.open_asks(room)?;
    if json {
        // the open asks only: the cycle and the unanswered-questions lines are text-form notes (#3097)
        for a in &open {
            println!("{}", a.json_row(ctx.now));
        }
        return Ok(());
    }
    for a in &open {
        let summary = a.summary(ctx.now);
        let gap = if summary.is_empty() { "" } else { " " };
        let state = if a.claimed { "claimed" } else { "unclaimed" };
        println!(
            "#{} {} {state} {}s{gap}{summary}: {}",
            a.seq,
            a.sender,
            klatch::domain::secs_between(ctx.now, a.ts),
            body_flat(&a.text)
        );
        // what the ask points at (#1318): inert text, one line each
        for line in klatch::domain::ref_lines(&a.refs, false) {
            println!("{line}");
        }
    }
    // a cycle through asks (#273): anyone can see it, and it names who yields
    let claims = ctx.t.claims(room).unwrap_or_default();
    for c in klatch::domain::ask_cycles(&open, &claims, ctx.now) {
        println!("ask cycle: {}; {} yields", c.describe(), c.yielder());
    }
    super::questions::unanswered_line(ctx, room);
    Ok(())
}

/// `klatch release ROOM --all`: free every claim the caller holds in the room, one release each (with the note), and nothing
/// of a session end (#3098). Another member's claim is never touched: the list is filtered by owner first.
fn release_all(ctx: &Ctx, room: &str, note: Option<&str>) -> Result<()> {
    let mine: Vec<String> = ctx
        .t
        .claims(room)?
        .into_iter()
        .filter(|c| c.owner == ctx.me)
        .map(|c| c.path)
        .collect();
    for path in &mine {
        match note {
            Some(n) => ctx.t.release_with_note(room, path, n)?,
            None => ctx.t.release(room, path)?,
        }
    }
    println!("released {} claim(s) in {room}", mine.len());
    super::never_read::mail_note(ctx.t, room);
    Ok(())
}

/// `klatch claims`: each claim with how its holder is doing (#3177): the JSON row always carries it, the text row only
/// for a holder not seen for a while or, with `--probe`, one whose process is gone.
pub(super) fn claims(ctx: &Ctx, room: &str, (json, mine, probe): (bool, bool, bool)) -> Result<()> {
    let claims = ctx.t.claims(room)?;
    if claims.is_empty() {
        return Ok(());
    }
    // the holders' state is a courtesy: a refused or failed read of the members leaves the plain row
    let members = ctx.t.who(room).unwrap_or_default();
    let exited = if probe {
        ctx.t.exited_members(room).unwrap_or_default()
    } else {
        Vec::new()
    };
    for c in claims {
        if mine && c.owner != ctx.me {
            continue;
        }
        let holder = klatch::domain::holder_of(&members, &exited, &c.owner, ctx.now);
        println!(
            "{}",
            if json {
                c.json_row_with_holder(ctx.now, &holder)
            } else {
                c.row_with_holder(ctx.now, &holder)
            }
        );
    }
    Ok(())
}
/// `klatch summary [ROOM]` (#1414): the human's one-screen view. It only reads, through the same guarded reads as
/// `board`, `claims` and `stuck`. Without a room it covers the rooms the caller joined except dms and ask rooms; a room
/// whose reads are refused is counted and never named, so it leaves no trace of what the refusal protects.
fn summary(ctx: &Ctx, room: Option<String>, with_main: Option<&str>) -> Result<()> {
    let t = ctx.t;
    // the named file is read first, so a refused file prints nothing; it is read only when the flag names one
    let main = with_main
        .map(super::summary_main::main_section)
        .transpose()?;
    let main = main.unwrap_or_default();
    let read = |room: &str| -> Result<klatch::domain::SummaryRoom> {
        Ok(klatch::domain::SummaryRoom {
            room: room.to_string(),
            board: t.board(room)?,
            claims: t.claims(room)?,
            waiters: t.claim_waiters(room)?,
            stuck: t.stuck(room)?,
        })
    };
    if let Some(room) = room {
        print!(
            "{}",
            klatch::domain::render_summary(&[read(&room)?], 0, 0, ctx.now)
        );
        print!("{main}");
        return Ok(());
    }
    let mut names = t.rooms()?;
    names.sort_by_key(|r| (r != DEFAULT_ROOM, r.clone()));
    let g = klatch::domain::gather(names, read);
    print!(
        "{}",
        klatch::domain::render_summary(&g.rooms, g.more, g.not_shown, ctx.now)
    );
    print!("{main}");
    Ok(())
}

/// The refusal for a member with no card in a room.
fn no_card(name: &str, room: &str) -> String {
    format!(
        "{} has no card in {}: not on its board (not in the room, or not seen for over 10 minutes)",
        klatch::domain::shown(name),
        klatch::domain::shown(room)
    )
}

#[cfg(test)]
mod echo_tests {
    use super::*;

    /// #1798: an older store may hold a claim whose path or reason has bidi or invisible characters.
    #[test]
    fn the_last_released_line_escapes_a_hostile_note() {
        let n = klatch::domain::ReleaseNote {
            owner: "bob".into(),
            note: "done\u{202e}gnp.exe\u{200b}\u{2800}".into(),
            ts: 10,
            attribution: klatch::domain::Attribution::Unattributed,
        };
        let line = last_release_line(&n, 40);
        assert!(
            line.contains("done\\u{202e}gnp.exe\\u{200b}\\u{2800}"),
            "{line}"
        );
        assert!(
            !line.contains(['\u{202e}', '\u{200b}', '\u{2800}']),
            "{line:?}"
        );
    }

    #[test]
    fn a_stored_claim_lists_with_hidden_characters_escaped() {
        let c = klatch::domain::Claim {
            path: "src/\u{202e}txt.exe".into(),
            owner: "bob".into(),
            reason: "r\u{200b}x\u{2800}".into(),
            expires: 100,
            scope: "git:\u{202e}x".into(),
            since: 0,
        };
        let line = c.row(40);
        assert!(line.contains("src/\\u{202e}txt.exe"), "{line}");
        assert!(line.contains("r\\u{200b}x\\u{2800}"), "{line}");
        assert!(line.contains("git:\\u{202e}x"), "{line}");
        assert!(
            !line.contains(['\u{202e}', '\u{200b}', '\u{2800}']),
            "{line:?}"
        );
    }

    /// #1798 (B): ZWNJ, ZWJ, VS16 and the no-break spaces are allowed in a claim path and reason (Persian, emoji, a
    /// macOS screenshot name), and `klatch claims` and the last-released line show each as an escape, never raw.
    #[test]
    fn an_allowed_invisible_character_is_listed_escaped() {
        let allowed = ['\u{200c}', '\u{200d}', '\u{fe0f}', '\u{a0}', '\u{202f}'];
        let text: String = allowed.iter().collect();
        let c = klatch::domain::Claim {
            path: format!("p{text}"),
            owner: "bob".into(),
            reason: format!("r{text}"),
            expires: 100,
            scope: String::new(),
            since: 0,
        };
        let n = klatch::domain::ReleaseNote {
            owner: "bob".into(),
            note: format!("n{text}"),
            ts: 10,
            attribution: klatch::domain::Attribution::Unattributed,
        };
        let line = c.row(40);
        let released = last_release_line(&n, 40);
        let escaped: String = allowed
            .iter()
            .map(|c| format!("\\u{{{:x}}}", *c as u32))
            .collect();
        assert!(line.contains(&format!("p{escaped}\tbob")), "{line}");
        assert!(line.ends_with(&format!("r{escaped}")), "{line}");
        assert!(released.contains(&format!("n{escaped}")), "{released}");
        assert!(!format!("{line}{released}").contains(allowed), "{line:?}");
    }

    /// Review of 91d2333c: a real ZWNJ and the ASCII text of its escape look different in `klatch claims` (path and
    /// reason), the last-released line and the `claimed` line. The corpus lives in the library's tests, so it is
    /// written out here.
    #[test]
    fn a_real_zwnj_and_its_typed_escape_look_different_in_every_claim_line() {
        let (real, literal) = ("src/a\u{200c}.rs", "src/a\\u{200c}.rs");
        let apart = |r: String, l: String| {
            assert_ne!(r, l);
            assert!(r.contains("a\\u{200c}.rs") && !r.contains("\\u{5c}"), "{r}");
            assert!(l.contains("a\\u{5c}u{200c}.rs"), "{l}");
        };
        let claim = |p: &str| klatch::domain::Claim {
            path: p.into(),
            owner: "bob".into(),
            reason: p.into(),
            expires: 100,
            scope: String::new(),
            since: 0,
        };
        let row = |p: &str| claim(p).row(40);
        let path = |p: &str| row(p).split('\t').next().unwrap().to_string();
        let reason = |p: &str| row(p).rsplit('\t').next().unwrap().to_string();
        apart(path(real), path(literal));
        apart(reason(real), reason(literal));
        let note = |p: &str| {
            last_release_line(
                &klatch::domain::ReleaseNote {
                    owner: "bob".into(),
                    note: p.into(),
                    ts: 10,
                    attribution: klatch::domain::Attribution::Unattributed,
                },
                40,
            )
        };
        apart(note(real), note(literal));
        apart(claimed_line(real, 60), claimed_line(literal, 60));
        apart(released_line(real), released_line(literal));
    }

    /// #1776: the words of a refused claim are typed text; none of them may reach the terminal raw.
    #[test]
    fn a_refused_claim_echoes_its_words_escaped() {
        let e = claim_target(
            "lobby".to_string(),
            &["\u{1b}]0;PWN\u{7}\u{1b}[2J\u{202e}\u{200b}".to_string()],
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("\\u{1b}"), "{e}");
        assert!(
            !e.chars().any(|c| c.is_control()) && !e.contains(['\u{202e}', '\u{200b}']),
            "{e:?}"
        );
    }

    #[test]
    fn a_missing_card_echoes_the_member_and_room_escaped() {
        let e = no_card("\u{1b}[2J\u{202e}\u{200b}", "\u{1b}[2J\u{202e}\u{200b}");
        assert!(e.contains("\\u{1b}"), "{e}");
        assert!(
            !e.chars().any(|c| c.is_control()) && !e.contains(['\u{202e}', '\u{200b}']),
            "{e:?}"
        );
    }
}

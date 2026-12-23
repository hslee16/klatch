//! Questions (#2767): `question`, `questions`, promotion to an ask, answering a question and the post-time hint.

use super::*;

/// `klatch question ROOM TEXT [--to MEMBER] [--topic WORD]`: posts `question: ...` and says its number. The same
/// guarded post as `post`, so the content checks, labels and limits are the ones every post meets.
pub(super) fn question(
    ctx: &Ctx,
    args: Vec<String>,
    (to, dm, topic): (Option<&str>, Option<&str>, Option<&str>),
    (refs, labels, files): (&[String], &[String], &[String]),
) -> Result<()> {
    if let Some(member) = dm {
        if super::ask_refs::given(refs, labels, files) {
            bail!(
                "--ref goes with a room question: klatch question ROOM TEXT --ref KIND:VALUE (a dm question carries no refs)"
            );
        }
        check_addressee(ctx, member, "klatch question --dm MEMBER <text>")?;
        question_dm(ctx, member, &args, topic)?;
        return Ok(());
    }
    let Some((room, text)) = args.split_first() else {
        bail!(
            "klatch question needs a room and text: klatch question ROOM <what you want to know>"
        );
    };
    if let Some(to) = to {
        check_addressee(ctx, to, "klatch question ROOM --to MEMBER <text>")?;
    }
    check_topic(topic)?;
    let text = question_text(text)?;
    if text.is_empty() {
        bail!(
            "a question needs text: klatch question {} <what you want to know>",
            klatch::domain::shown(room)
        );
    }
    let text = text.as_str();
    let refs = super::ask_refs::build_refs(refs, labels, files)?;
    let body = klatch::domain::question_body(to, topic, text);
    let posted = if refs.is_empty() {
        ctx.t.post(room, &body)?
    } else {
        ctx.t.post_ask(room, &body, (None, &refs))?
    };
    let declared = match refs.len() {
        0 => String::new(),
        1 => ", 1 ref".to_string(),
        n => format!(", {n} refs"),
    };
    println!(
        "asked question #{} in {room}{declared} (queued; no deliverable owed; `klatch wait {room}` for the answer)",
        posted.seq
    );
    super::never_read::note(ctx.t, room);
    super::never_read::mail_note(ctx.t, room);
    // the `@name` of --to gets the mention notes of any post (#2777)
    if let Ok(members) = ctx.t.who(room) {
        for note in klatch::domain::mention_notes(&body, ctx.me, &members, ctx.now) {
            eprintln!("{note}");
        }
    }
    Ok(())
}

/// The member a question is addressed to must be a name, and not the asker. `usage` is the command line shown with it.
fn check_addressee(ctx: &Ctx, name: &str, usage: &str) -> Result<()> {
    if !klatch::domain::valid_name(name) {
        bail!(
            "`{}` is not a member name: {usage}",
            klatch::domain::shown(name)
        );
    }
    if name == ctx.me {
        bail!("you cannot ask yourself a question: {usage}");
    }
    Ok(())
}

/// A topic, when given, is one word.
fn check_topic(topic: Option<&str>) -> Result<()> {
    if let Some(topic) = topic
        && !klatch::domain::valid_topic(topic)
    {
        bail!("a topic is one word of a-z 0-9 _ . - (up to 32 characters)");
    }
    Ok(())
}

/// The words of a question joined, trimmed, without a leading `question:` the asker typed.
fn question_text(words: &[String]) -> Result<String> {
    let text = text_words(words)?;
    let text = text.trim();
    let text = text
        .strip_prefix(klatch::domain::QUESTION_PREFIX)
        .unwrap_or(text)
        .trim();
    Ok(text.to_string())
}

/// `klatch question --dm MEMBER TEXT` (#2767): the question as a dm, through the same `dm` as `klatch ask --to` (no new
/// privilege; the ceiling, labels and content checks are the dm's). The body names the member with `@`, as `--to`
/// does, so the list, the promotion rule and the gone display read it the same way. Nothing is posted in a shared
/// room, and a dm question is never escalated to a coordinator: the dm is private.
fn question_dm(ctx: &Ctx, member: &str, args: &[String], topic: Option<&str>) -> Result<()> {
    check_topic(topic)?;
    let text = question_text(args)?;
    if text.is_empty() {
        bail!(
            "a question needs text: klatch question --dm {} <what you want to know>",
            klatch::domain::shown(member)
        );
    }
    let shares = ctx.t.rooms().is_ok_and(|rooms| {
        rooms.iter().any(|r| {
            ctx.t
                .who(r)
                .is_ok_and(|ms| ms.iter().any(|m| m.name == member))
        })
    });
    if !shares {
        bail!(
            "{} is not a member you share a room with; nothing was sent (join a room they are in, or check the name with `klatch who`)",
            klatch::domain::shown(member)
        );
    }
    let body = klatch::domain::question_body(Some(member), topic, &text);
    let (room, posted) = ctx.t.dm(member, &body, None)?;
    println!(
        "asked question #{} of {member} in room {room} (private, queued; no deliverable owed; `klatch wait {room}` for the answer)",
        posted.seq
    );
    super::never_read::other_dm_mail_note(ctx.t, &room);
    eprintln!("{}", klatch::domain::dm_wake_note(member));
    super::gone::dm_note(ctx, member, &room, posted.seq);
    Ok(())
}

/// `klatch questions ROOM [--all]`: the open questions, unanswered ones first.
pub(super) fn questions(ctx: &Ctx, room: &str, all: bool) -> Result<()> {
    let mut open = ctx.t.open_questions(room, all)?;
    klatch::domain::sort_questions(&mut open, ctx.now);
    if open.is_empty() {
        println!("no open questions");
    }
    let members = ctx.t.who(room).unwrap_or_default();
    for q in &open {
        let promoted = q
            .promoted_to
            .map_or(String::new(), |m| format!(" [promoted to ask #{m}]"));
        // an addressee that said done or has no live session cannot read it: said at once (#2767)
        let gone = q.to.as_ref().is_some_and(|to| {
            members
                .iter()
                .any(|m| &m.name == to && klatch::domain::is_gone(m, ctx.now))
        });
        println!(
            "{}{promoted}",
            klatch::domain::question_line(q, ctx.now, gone)
        );
        // what the question points at (#1318): inert text, one line each, as under an ask
        for line in klatch::domain::ref_lines(&q.refs, false) {
            println!("{line}");
        }
    }
    Ok(())
}

/// The trailing line of `klatch asks`: how many questions have gone unanswered. Nothing when none, or when the read
/// fails.
pub(super) fn unanswered_line(ctx: &Ctx, room: &str) {
    let Ok(open) = ctx.t.open_questions(room, false) else {
        return;
    };
    let n = open.iter().filter(|q| q.unanswered(ctx.now)).count();
    if n > 0 {
        println!(
            "{n} unanswered question{} (klatch questions {room})",
            if n == 1 { "" } else { "s" }
        );
    }
}

/// The text of the ask that promotes question `n` of `room`, with the marker the board reads. Refused unless the
/// question is open and the caller is its asker or its addressee; a second promotion is refused too.
pub(super) fn promotion_text(
    ctx: &Ctx,
    room: &str,
    seq: i64,
    text: &[String],
) -> Result<Vec<String>> {
    let found = ctx.t.open_questions(room, true)?;
    let Some(q) = found.iter().find(|q| q.seq == seq) else {
        bail!(
            "#{seq} is not an open question in {} (answered, closed or no such number); nothing was posted",
            klatch::domain::shown(room)
        );
    };
    if let Some(m) = q.promoted_to {
        bail!(
            "question #{seq} was already promoted to ask #{}; nothing was posted",
            klatch::domain::shown(m.to_string())
        );
    }
    if !q.may_promote(ctx.me) {
        bail!(
            "only the asker or the addressee may promote question #{seq}; nothing was posted (ask your own: klatch ask ROOM TEXT)"
        );
    }
    let need = text_words(text)?;
    let need = if need.trim().is_empty() {
        q.text.clone()
    } else {
        need.trim().to_string()
    };
    Ok(vec![format!("{need} (from question #{seq})")])
}

/// `answer` on an open question: posts `answer to #N:` with no claim (a question has none). `false` when `n` is not
/// an open question of the room, so the caller goes on as for an ask.
pub(super) fn answer_question(ctx: &Ctx, room: &str, seq: i64, text: &str) -> Result<bool> {
    let open = ctx.t.open_questions(room, true).unwrap_or_default();
    let Some(q) = open
        .iter()
        .find(|q| q.seq == seq && q.promoted_to.is_none())
    else {
        return Ok(false);
    };
    if q.sender == ctx.me {
        bail!(
            "question #{seq} is yours: an answer from you does not end it; close it with `klatch post {} \"closed #{seq}\"`",
            klatch::domain::shown(room)
        );
    }
    ctx.t.post(room, &format!("answer to #{seq}: {text}"))?;
    println!("answered question #{seq} in {room} (queued)");
    Ok(true)
}

/// Whether `body` is an answer or a close of an open question of `room`.
pub(super) fn names_open_question(t: &dyn Transport, room: &str, body: &str) -> bool {
    let target =
        klatch::domain::answer_target(body).or_else(|| klatch::domain::closed_target(body));
    let Some(n) = target else { return false };
    t.open_questions(room, true)
        .is_ok_and(|qs| qs.iter().any(|q| q.seq == n))
}

/// The one-line hint after a plain post that reads as a question to a member or as a request for work, on standard
/// error. Never an error. The sender's own recent posts in the room set the once-per-five-minutes rule.
pub(super) fn post_hint_note(t: &dyn Transport, room: &str, (me, now): (&str, i64), body: &str) {
    if klatch::domain::classify_post(body).is_none() {
        return;
    }
    let dm = room.starts_with(klatch::domain::DM_PREFIX);
    let range = klatch::gateway::HistoryRange {
        since: None,
        last: Some(20),
    };
    let recent: Vec<(i64, String)> = t
        .history(room, range)
        .map(|h| {
            h.messages
                .into_iter()
                .filter(|m| m.sender == me && m.body != body)
                .map(|m| (klatch::domain::secs_between(now, m.ts), m.body))
                .collect()
        })
        .unwrap_or_default();
    let recent: Vec<(i64, &str)> = recent.iter().map(|(a, b)| (*a, b.as_str())).collect();
    if let Some(hint) = klatch::domain::post_hint(body, dm, &recent) {
        eprintln!("{}", klatch::domain::hint_note(hint, room));
    }
}

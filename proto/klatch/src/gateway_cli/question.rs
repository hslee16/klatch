//! `question`, `questions` and `ask --from-question` over the gateway (#2853, #2767). Each is the wire call the direct
//! command maps to (`post` or `dm` with a reserved body, `questions`), so the daemon checks the credential, the label,
//! the clearance and the content on each one. Who may promote a question is the same rule as the direct command's, and
//! the fold holds it again whoever posts the ask.

use super::Call;
use super::talk::{self, Said, say};
use crate::client::{Client, PostRequest};
use crate::domain::{
    AskRef, OpenQuestion, QUESTION_PREFIX, dm_wake_note, question_body, question_line, ref_lines,
    safe_line, shown, valid_name, valid_topic,
};
use anyhow::{Result, bail};
use serde_json::Value;
use std::io::Write;

/// The calls of this module.
pub(super) fn run(
    client: &mut Client,
    call: &Call,
    now: i64,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<()> {
    let said = match call {
        Call::Question {
            room,
            text,
            to,
            topic,
            refs,
        } => ask_in_room(client, (room, text), (to, topic), refs)?,
        Call::QuestionDm {
            member,
            text,
            topic,
        } => ask_in_dm(client, (member, text), topic)?,
        Call::Questions { room, all } => {
            let rooms = match room {
                Some(r) => vec![r.clone()],
                None => client.my_rooms()?,
            };
            if rooms.is_empty() {
                writeln!(out, "you have not joined any room (klatch join <room>)")?;
            }
            // one room at a time, so what was listed is shown even when a later room is refused
            for r in &rooms {
                if room.is_none() {
                    say(Said::line(header(r)), out, err)?;
                }
                say(list(client, r, (now, *all))?, out, err)?;
            }
            return Ok(());
        }
        Call::Promote {
            room,
            number,
            text,
            scope,
            refs,
        } => {
            let need = promotion_text(client, (room, *number), text)?;
            let ask = Call::Ask {
                room: room.clone(),
                text: need,
                scope: scope.clone(),
                refs: refs.clone(),
            };
            return talk::run(client, &ask, (out, err));
        }
        _ => bail!("not a question command"),
    };
    say(said, out, err)?;
    Ok(())
}

fn header(room: &str) -> String {
    format!("[{}]", safe_line(room))
}

/// The text of a question, without the prefix a caller may have typed; `None` when nothing is left.
fn question_text(text: &str) -> Option<&str> {
    let text = text.trim();
    let text = text.strip_prefix(QUESTION_PREFIX).unwrap_or(text).trim();
    (!text.is_empty()).then_some(text)
}

fn check_topic(topic: Option<&str>) -> Result<()> {
    if topic.is_some_and(|t| !valid_topic(t)) {
        bail!("a topic is one word of a-z 0-9 _ . - (up to 32 characters)");
    }
    Ok(())
}

fn ask_in_room(
    client: &mut Client,
    (room, text): (&str, &str),
    (to, topic): (&Option<String>, &Option<String>),
    refs: &[AskRef],
) -> Result<Said> {
    let (to, topic) = (to.as_deref(), topic.as_deref());
    if let Some(to) = to {
        if !valid_name(to) {
            bail!(
                "`{}` is not a member name: klatch question ROOM --to MEMBER <text>",
                shown(to)
            );
        }
        if to == client.member {
            bail!("you cannot ask yourself a question: klatch question ROOM --to MEMBER <text>");
        }
    }
    check_topic(topic)?;
    let Some(text) = question_text(text) else {
        bail!(
            "a question needs text: klatch question {} <what you want to know>",
            shown(room)
        );
    };
    let inputs = talk::ref_inputs(refs);
    let body = question_body(to, topic, text);
    let (seq, _) = client.post(PostRequest::new(room, &body).refs(&inputs))?;
    let declared = match refs.len() {
        0 => String::new(),
        1 => ", 1 ref".to_string(),
        n => format!(", {n} refs"),
    };
    let room = safe_line(room);
    Ok(Said::line(format!(
        "asked question #{seq} in {room}{declared} (queued; no deliverable owed; `klatch wait {room}` for the answer)"
    )))
}

/// `question --dm`: only to a member the caller shares a room with, as `ask --to`.
fn ask_in_dm(
    client: &mut Client,
    (member, text): (&str, &str),
    topic: &Option<String>,
) -> Result<Said> {
    let topic = topic.as_deref();
    if !valid_name(member) {
        bail!(
            "`{}` is not a member name: klatch question --dm MEMBER <text>",
            shown(member)
        );
    }
    if member == client.member {
        bail!("you cannot ask yourself a question: klatch question --dm MEMBER <text>");
    }
    check_topic(topic)?;
    let Some(text) = question_text(text) else {
        bail!(
            "a question needs text: klatch question --dm {} <what you want to know>",
            shown(member)
        );
    };
    talk::require_shared_room(client, member)?;
    let (room, seq, _) = client.dm(member, &question_body(Some(member), topic, text), None)?;
    let room = safe_line(&room);
    Ok(Said {
        out: vec![format!(
            "asked question #{seq} of {} in room {room} (private, queued; no deliverable owed; `klatch wait {room}` for the answer)",
            safe_line(member)
        )],
        err: vec![dm_wake_note(member)],
    })
}

/// The room's questions as the daemon folds them, in its order, each with whether its addressee is gone.
pub(super) fn open(
    client: &mut Client,
    room: &str,
    all: bool,
) -> Result<Vec<(OpenQuestion, bool)>> {
    client
        .questions(room, all)?
        .iter()
        .map(|v| Ok((from_wire(v)?, v["addressee_gone"] == true)))
        .collect()
}

fn from_wire(v: &Value) -> Result<OpenQuestion> {
    let text = |k: &str| v[k].as_str().map(String::from);
    let (Some(seq), Some(sender), Some(body), Some(ts)) = (
        v["seq"].as_i64(),
        text("sender"),
        text("text"),
        v["ts"].as_i64(),
    ) else {
        bail!("the gateway answered `questions` with a question this client cannot read");
    };
    let refs: Vec<crate::protocol::WireRef> = match &v["refs"] {
        Value::Null => Vec::new(),
        refs => serde_json::from_value(refs.clone())?,
    };
    Ok(OpenQuestion {
        seq,
        sender,
        text: body,
        ts,
        topic: text("topic"),
        to: text("to"),
        promoted_to: v["promoted_to"].as_i64(),
        refs: refs.iter().map(talk::ask_ref).collect(),
    })
}

fn list(client: &mut Client, room: &str, (now, all): (i64, bool)) -> Result<Said> {
    let found = open(client, room, all)?;
    let mut said = Said::default();
    if found.is_empty() {
        said.out.push("no open questions".into());
    }
    for (q, gone) in &found {
        let mut line = question_line(q, now, *gone);
        if let Some(m) = q.promoted_to {
            line.push_str(&format!(" [promoted to ask #{m}]"));
        }
        said.out.push(line);
        said.out.extend(ref_lines(&q.refs, false));
    }
    Ok(said)
}

/// The need of the ask that promotes question `n`, ending in the marker the fold reads. Refused unless the question is
/// open and the caller is its asker or addressee.
fn promotion_text(client: &mut Client, (room, n): (&str, i64), text: &str) -> Result<String> {
    let found = open(client, room, true)?;
    let Some((q, _)) = found.iter().find(|(q, _)| q.seq == n) else {
        bail!(
            "#{} is not an open question in {} (answered, closed or no such number); nothing was posted",
            shown(n.to_string()),
            shown(room)
        );
    };
    if let Some(m) = q.promoted_to {
        bail!(
            "question #{} was already promoted to ask #{}; nothing was posted",
            shown(n.to_string()),
            shown(m.to_string())
        );
    }
    if !q.may_promote(&client.member) {
        bail!(
            "only the asker or the addressee may promote question #{}; nothing was posted (ask your own: klatch ask ROOM TEXT)",
            shown(n.to_string())
        );
    }
    let need = match text.trim() {
        "" => q.text.as_str(),
        given => given,
    };
    Ok(format!("{need} (from question #{n})"))
}

#[cfg(test)]
mod tests {
    use super::super::Call;
    use super::super::tests::{World, call};
    use crate::domain::AskRef;

    fn question(room: &str, text: &str, to: Option<&str>) -> Call {
        Call::Question {
            room: room.into(),
            text: text.into(),
            to: to.map(String::from),
            topic: None,
            refs: vec![],
        }
    }

    fn questions(room: Option<&str>, all: bool) -> Call {
        Call::Questions {
            room: room.map(String::from),
            all,
        }
    }

    fn promote(room: &str, number: i64, text: &str) -> Call {
        Call::Promote {
            room: room.into(),
            number,
            text: text.into(),
            scope: None,
            refs: vec![],
        }
    }

    fn answer(room: &str, number: i64, text: &str) -> Call {
        Call::Answer {
            room: room.into(),
            number,
            text: text.into(),
        }
    }

    fn history(room: &str) -> Call {
        Call::History {
            room: Some(room.into()),
            last: None,
            since: None,
        }
    }

    #[test]
    fn a_question_is_listed_with_its_addressee_topic_and_refs() {
        let w = World::new("gwcli-q-list");
        let (mut alice, mut bob) = (w.member("alice"), w.member("bob"));
        call(&mut bob, super::super::tests::post("r", "hi")).unwrap();
        let asked = Call::Question {
            room: "r".into(),
            text: "question: which court?".into(),
            to: Some("bob".into()),
            topic: Some("venue".into()),
            refs: vec![AskRef {
                kind: "ticket".into(),
                value: "o/r#4".into(),
                label: None,
                snippet: Some("abc".into()),
            }],
        };
        let (said, _) = call(&mut alice, asked).unwrap();
        assert!(said.contains("asked question #2 in r, 1 ref"), "{said}");
        let (list, _) = call(&mut bob, questions(Some("r"), false)).unwrap();
        assert!(
            list.contains("#2 alice 0s to bob topic venue: which court?"),
            "{list}"
        );
        assert!(
            list.contains("ref ticket o/r#4") && list.contains("[snippet 3 bytes]"),
            "{list}"
        );
        assert!(!list.contains("question: question:"), "{list}");
        let (every, _) = call(&mut bob, questions(None, false)).unwrap();
        assert!(
            every.contains("[r]") && every.contains("#2 alice"),
            "{every}"
        );
    }

    #[test]
    fn a_bad_question_is_refused_and_posts_nothing() {
        let w = World::new("gwcli-q-bad");
        let mut alice = w.member("alice");
        for (bad, why) in [
            (question("r", "  ", None), "needs text"),
            (question("r", "question:", None), "needs text"),
            (question("r", "me?", Some("alice")), "yourself"),
            (question("r", "who?", Some("no one")), "not a member name"),
            (
                Call::Question {
                    room: "r".into(),
                    text: "x".into(),
                    to: None,
                    topic: Some("Two Words".into()),
                    refs: vec![],
                },
                "topic",
            ),
        ] {
            let e = call(&mut alice, bad).unwrap_err();
            assert!(e.contains(why), "{why}: {e}");
        }
        let (list, _) = call(&mut alice, questions(Some("r"), true)).unwrap_or_default();
        assert!(!list.contains('#'), "{list}");
    }

    #[test]
    fn a_question_is_answered_without_a_claim_and_the_asker_may_not_answer_it() {
        let w = World::new("gwcli-q-answer");
        let (mut alice, mut bob) = (w.member("alice"), w.member("bob"));
        call(&mut alice, question("r", "which court?", None)).unwrap();
        let own = call(&mut alice, answer("r", 1, "me")).unwrap_err();
        assert!(own.contains("is yours"), "{own}");
        let (said, _) = call(&mut bob, answer("r", 1, "the county court")).unwrap();
        assert!(said.contains("answered question #1 in r"), "{said}");
        assert!(bob.claim_owners("r").unwrap().is_empty());
        let (list, _) = call(&mut alice, questions(Some("r"), false)).unwrap();
        assert!(list.contains("no open questions"), "{list}");
        let gone = call(&mut bob, answer("r", 1, "again")).unwrap_err();
        assert!(gone.contains("not an open ask"), "{gone}");
    }

    #[test]
    fn only_the_asker_or_the_addressee_promotes_and_only_once() {
        let w = World::new("gwcli-q-promote");
        let (mut alice, mut bob, mut carol) =
            (w.member("alice"), w.member("bob"), w.member("carol"));
        call(&mut bob, super::super::tests::post("r", "hi")).unwrap();
        call(&mut alice, question("r", "who fixes it?", Some("bob"))).unwrap();
        let other = call(&mut carol, promote("r", 2, "")).unwrap_err();
        assert!(other.contains("only the asker or the addressee"), "{other}");
        let (said, _) = call(&mut bob, promote("r", 2, "")).unwrap();
        assert!(said.contains("asked #3 in r"), "{said}");
        let (seen, _) = call(&mut alice, history("r")).unwrap();
        assert!(
            seen.contains("seeking: who fixes it? (from question #2)"),
            "{seen}"
        );
        let twice = call(&mut alice, promote("r", 2, "again")).unwrap_err();
        assert!(twice.contains("already promoted to ask #3"), "{twice}");
        let none = call(&mut alice, promote("r", 9, "")).unwrap_err();
        assert!(none.contains("not an open question"), "{none}");
        let (all, _) = call(&mut alice, questions(Some("r"), true)).unwrap();
        assert!(all.contains("[promoted to ask #3]"), "{all}");
    }

    #[test]
    fn a_dm_question_goes_to_the_dm_of_a_shared_room_member_only() {
        let w = World::new("gwcli-q-dm");
        let (mut alice, mut bob) = (w.member("alice"), w.member("bob"));
        call(&mut bob, super::super::tests::post("r", "hi")).unwrap();
        call(&mut alice, super::super::tests::post("r", "hi")).unwrap();
        let dm = |member: &str| Call::QuestionDm {
            member: member.into(),
            text: "you there?".into(),
            topic: None,
        };
        let stranger = call(&mut alice, dm("nobody")).unwrap_err();
        assert!(stranger.contains("share a room"), "{stranger}");
        let me = call(&mut alice, dm("alice")).unwrap_err();
        assert!(me.contains("yourself"), "{me}");
        let (said, note) = call(&mut alice, dm("bob")).unwrap();
        assert!(
            said.contains("asked question #1 of bob in room dm.alice.bob"),
            "{said}"
        );
        assert!(!note.is_empty());
        let (list, _) = call(&mut bob, questions(Some("dm.alice.bob"), false)).unwrap();
        assert!(
            list.contains("to bob") && list.contains(": you there?"),
            "{list}"
        );
        let (room, _) = call(&mut bob, history("r")).unwrap();
        assert!(!room.contains("you there?"), "{room}");
    }
}

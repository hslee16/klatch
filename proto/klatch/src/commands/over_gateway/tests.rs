//! Which `Call` each worker command becomes, and what each refusal says.

use super::*;
use clap::Parser;

fn call(line: &str) -> Result<Call> {
    let cli = crate::Cli::try_parse_from(std::iter::once("klatch").chain(line.split(' ')))
        .unwrap_or_else(|e| panic!("{line}: {e}"));
    match cli.cmd {
        Cmd::Messaging(c) => messaging(c),
        Cmd::Work(c) => work(c),
        Cmd::Wait(c) => wait(c),
        _ => panic!("{line}: not a gateway command"),
    }
}

fn refusal(line: &str) -> String {
    match call(line) {
        Ok(_) => panic!("{line}: not refused"),
        Err(e) => e.to_string(),
    }
}

macro_rules! becomes {
    ($line:literal, $want:pat $(if $check:expr)?) => {
        assert!(
            matches!(call($line).unwrap_or_else(|e| panic!("{}: {e}", $line)), $want $(if $check)?),
            "{}",
            $line
        )
    };
}

#[test]
fn each_messaging_command_is_its_call() {
    becomes!("join lab", Call::Join { room } if room == "lab");
    becomes!("post lab a b", Call::Post { room, body, label: None, handoff: None }
        if room == "lab" && body == "a b");
    becomes!("fact --how ran lab x", Call::Post { room, body, label: None, handoff: None }
        if room == "lab" && body.contains('x'));
    becomes!("dm bo hi there", Call::Dm { member, body, label: None }
        if member == "bo" && body == "hi there");
    becomes!("answer lab 4 yes", Call::Answer { room, number: 4, text }
        if room == "lab" && text == "yes");
    becomes!("read lab --peek", Call::Read { room, peek: true, count: false } if room == "lab");
    becomes!(
        "history lab --last 3",
        Call::History {
            room: Some(_),
            last: Some(3),
            since: None
        }
    );
    becomes!("find lab two words", Call::Find { room, text } if room == "lab" && text == "two words");
    becomes!(
        "who lab",
        Call::Who {
            room: Some(_),
            all: false
        }
    );
    becomes!("status lab done", Call::Status { room, status } if room == "lab" && status == "done");
}

#[test]
fn each_ask_and_question_form_is_its_call() {
    becomes!("ask lab review: x", Call::Ask { room, text, scope: None, refs }
        if room == "lab" && text == "review: x" && refs.is_empty());
    becomes!("ask --scope s lab x", Call::Ask { scope: Some(_), .. });
    becomes!("ask --to bo are you", Call::AskTo { member, text } if member == "bo" && text == "are you");
    becomes!("ask --from-question 7 lab more", Call::Promote { room, number: 7, text, .. }
        if room == "lab" && text == "more");
    becomes!("question lab why", Call::Question { room, text, to: None, topic: None, refs }
        if room == "lab" && text == "why" && refs.is_empty());
    becomes!("question --dm bo why", Call::QuestionDm { member, text, topic: None }
        if member == "bo" && text == "why");
}

#[test]
fn ask_and_question_refusals_say_what_to_type() {
    for (line, want) in [
        (
            "ask --to bo --from-question 7 x",
            "--from-question goes with a room ask",
        ),
        ("ask --to bo --scope s x", "--scope goes with a room ask"),
        ("ask --to bo --ref pr:1 x", ask_refs::DM_REFUSAL),
        ("ask", "klatch ask needs a room and text"),
        (
            "question --dm bo --ref pr:1 x",
            "--ref goes with a room question",
        ),
        ("question", "klatch question needs a room and text"),
    ] {
        let said = refusal(line);
        assert!(said.contains(want), "{line}: {said}");
    }
}

#[test]
fn each_work_and_wait_command_is_its_call_or_is_refused() {
    becomes!("claim lab src/a.rs", Call::Claim { room, path, ttl: None, reason: None, shared: false }
        if room == "lab" && path == "src/a.rs");
    becomes!("release lab src/a.rs", Call::Release { path, note: None, .. } if path == "src/a.rs");
    becomes!(
        "questions lab",
        Call::Questions {
            room: Some(_),
            all: false
        }
    );
    becomes!(
        "claims lab",
        Call::Claims {
            room: Some(_),
            json: false
        }
    );
    becomes!("board lab", Call::Board { room: Some(_) });
    becomes!("wait lab --timeout 5", Call::Wait { rooms, timeout: 5, peek: false, .. }
        if rooms == ["lab"]);
    for (line, want) in [
        ("claim lab a --anchor run:1", "claim --anchor"),
        ("release lab --all", "release --all"),
        ("claims lab --mine", "claims --mine"),
        ("claims lab --probe", "claims --probe"),
        ("board lab --all", "board --all"),
        ("who lab --probe", "not available through the gateway"),
        ("wait lab --json", "not available through the gateway"),
    ] {
        let said = refusal(line);
        assert!(said.contains(want), "{line}: {said}");
    }
}

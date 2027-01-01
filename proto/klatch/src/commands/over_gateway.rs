//! A worker's command over the daemon's socket (#2853): which commands the gateway client serves, and an error naming
//! the rest. Nothing here opens the store, so nothing falls back to it.

use super::agents::HookArgs;
use super::{ask_refs, claim_target, text_words};
use crate::Cmd;
use crate::args::{AgentsCmd, MessagingCmd, WaitCmd, WorkCmd};
use anyhow::{Result, bail};
use klatch::gateway_cli::{Call, unsupported};
use std::path::Path;

/// Run `cmd` over the daemon socket at `socket`.
pub(crate) fn run(socket: &Path, cmd: Cmd) -> Result<()> {
    if let Cmd::Agents(AgentsCmd::Hook {
        event,
        format,
        board,
        no_join,
        checkpoint,
        machine_status,
        stop_warn,
        stop_mail,
        record_only,
        owed,
        passive_claims,
        pre_edit_warn,
        pre_edit_claims,
        source,
    }) = cmd
    {
        let args = HookArgs {
            event,
            bare_context: format.as_deref() == Some("context"),
            plain_text: format.as_deref() == Some("text"),
            board,
            no_join,
            checkpoint,
            machine_status,
            stop_warn,
            stop_mail,
            record_only,
            owed,
            passive_claims,
            pre_edit_warn,
            pre_edit_claims,
            source,
        };
        return super::hook_over_gateway::run(socket, &args)
            .map_err(|e| e.context(klatch::gateway_cli::HookUnserved));
    }
    let call = match cmd {
        Cmd::Messaging(cmd) => messaging(cmd)?,
        Cmd::Work(cmd) => work(cmd)?,
        Cmd::Wait(cmd) => wait(cmd)?,
        _ => return Err(unsupported(&command_name())),
    };
    klatch::gateway_cli::run(socket, call)
}

fn messaging(cmd: MessagingCmd) -> Result<Call> {
    match cmd {
        c @ MessagingCmd::Ask { .. } => ask(c),
        c @ MessagingCmd::Question { .. } => question(c),
        c @ (MessagingCmd::Goal { .. }
        | MessagingCmd::Part { .. }
        | MessagingCmd::PartDone { .. }
        | MessagingCmd::Fact { .. }) => record(&c),
        c @ (MessagingCmd::Join { .. }
        | MessagingCmd::Post { .. }
        | MessagingCmd::Dm { .. }
        | MessagingCmd::Answer { .. }
        | MessagingCmd::Status { .. }) => write(c),
        c => look(c),
    }
}

/// The commands that say something as typed: `join`, `post`, `dm`, `answer`, `status`.
fn write(cmd: MessagingCmd) -> Result<Call> {
    Ok(match cmd {
        MessagingCmd::Join { room } => Call::Join { room },
        MessagingCmd::Post {
            room,
            body,
            label,
            kind,
            payload,
        } => Call::Post {
            room,
            body: text_words(&body)?,
            label,
            handoff: kind.map(|k| (k, payload)),
        },
        MessagingCmd::Dm {
            member,
            body,
            label,
        } => Call::Dm {
            member,
            body: text_words(&body)?,
            label,
        },
        MessagingCmd::Answer { room, number, text } => Call::Answer {
            room,
            number,
            text: text_words(&text)?,
        },
        MessagingCmd::Status { room, status } => Call::Status {
            room,
            status: text_words(&status)?,
        },
        _ => return Err(unsupported(&command_name())),
    })
}

/// The commands that only look: `read`, `history`, `find`, `who`.
fn look(cmd: MessagingCmd) -> Result<Call> {
    Ok(match cmd {
        MessagingCmd::Read {
            room,
            peek,
            count,
            json: false,
        } => Call::Read { room, peek, count },
        MessagingCmd::History {
            room,
            last,
            since,
            json: false,
            decisions: false,
        } => Call::History { room, last, since },
        MessagingCmd::Find { room, text } => Call::Find {
            room,
            text: text.join(" "),
        },
        // the process table of the gateway's machine says nothing here: `--probe` falls through as unsupported
        MessagingCmd::Who {
            room,
            all,
            probe: false,
            json: false,
        } => Call::Who { room, all },
        _ => return Err(unsupported(&command_name())),
    })
}

/// `goal`, `part`, `part-done` and `fact`: the record line, posted.
fn record(cmd: &MessagingCmd) -> Result<Call> {
    let (room, body) = super::records::record_post(cmd).expect("a record command")?;
    Ok(Call::Post {
        room,
        body: text_words(&[body])?,
        label: None,
        handoff: None,
    })
}

/// `ask`: to a member with `--to`, else in a room.
fn ask(cmd: MessagingCmd) -> Result<Call> {
    let MessagingCmd::Ask {
        args,
        to,
        scope,
        refs,
        ref_labels,
        ref_snippet_files,
        from_question,
    } = cmd
    else {
        return Err(unsupported(&command_name()));
    };
    let given = ask_refs::given(&refs, &ref_labels, &ref_snippet_files);
    if let Some(member) = to {
        if from_question.is_some() {
            bail!("--from-question goes with a room ask: klatch ask ROOM --from-question N [TEXT]");
        }
        if scope.is_some() {
            bail!(
                "--scope goes with a room ask: klatch ask ROOM TEXT --scope S (a dm ask carries no scope)"
            );
        }
        if given {
            bail!(ask_refs::DM_REFUSAL);
        }
        let text = text_words(&args)?;
        return Ok(Call::AskTo { member, text });
    }
    let Some((room, text)) = args.split_first() else {
        bail!("klatch ask needs a room and text, or --to MEMBER and text");
    };
    let refs = ask_refs::build_refs(&refs, &ref_labels, &ref_snippet_files)?;
    let (room, text) = (room.clone(), text_words(text)?);
    Ok(match from_question {
        Some(number) => Call::Promote {
            room,
            number,
            text,
            scope,
            refs,
        },
        None => Call::Ask {
            room,
            text,
            scope,
            refs,
        },
    })
}

/// `question`: in the dm with a member with `--dm`, else in a room.
fn question(cmd: MessagingCmd) -> Result<Call> {
    let MessagingCmd::Question {
        args,
        to,
        dm,
        topic,
        refs,
        ref_labels,
        ref_snippet_files,
    } = cmd
    else {
        return Err(unsupported(&command_name()));
    };
    if let Some(member) = dm {
        if ask_refs::given(&refs, &ref_labels, &ref_snippet_files) {
            bail!(
                "--ref goes with a room question: klatch question ROOM TEXT --ref KIND:VALUE (a dm question carries no refs)"
            );
        }
        let text = text_words(&args)?;
        return Ok(Call::QuestionDm {
            member,
            text,
            topic,
        });
    }
    let Some((room, text)) = args.split_first() else {
        bail!(
            "klatch question needs a room and text: klatch question ROOM <what you want to know>"
        );
    };
    Ok(Call::Question {
        room: room.clone(),
        text: text_words(text)?,
        to,
        topic,
        refs: ask_refs::build_refs(&refs, &ref_labels, &ref_snippet_files)?,
    })
}

fn work(cmd: WorkCmd) -> Result<Call> {
    Ok(match cmd {
        WorkCmd::Claim {
            room,
            path,
            more,
            ttl,
            reason,
            shared,
            anchor,
        } => {
            if anchor.is_some() {
                return Err(unsupported("claim --anchor"));
            }
            Call::Claim {
                room,
                path: claim_target(path, &more)?,
                ttl,
                reason: Some(reason).filter(|r| !r.is_empty()),
                shared,
            }
        }
        WorkCmd::Release {
            room,
            path: Some(path),
            all: false,
            note,
        } => Call::Release { room, path, note },
        // the wire `release` names one path: `--all` is a loop over the caller's claims, run directly
        WorkCmd::Release { .. } => return Err(unsupported("release --all")),
        WorkCmd::Questions { room, all } => Call::Questions { room, all },
        WorkCmd::Claims {
            room,
            json,
            mine: false,
            probe: false,
        } => Call::Claims { room, json },
        WorkCmd::Claims { mine: true, .. } => return Err(unsupported("claims --mine")),
        // the probe reads the process table of this machine; the wire `claims` rows carry no holder state either
        WorkCmd::Claims { probe: true, .. } => return Err(unsupported("claims --probe")),
        // the wire `board` takes no `all`, so the flag is refused rather than dropped
        WorkCmd::Board { all: true, .. } => return Err(unsupported("board --all")),
        WorkCmd::Board { room, all: false } => Call::Board { room },
        // the caller's own numbers only: a room's counts and `--check` are not served yet
        WorkCmd::Stats {
            room,
            me: true,
            json,
            check: false,
            ..
        } => Call::SelfStats { room, json },
        _ => return Err(unsupported(&command_name())),
    })
}

/// `wait`, its filters as typed: the gateway client applies them.
fn wait(cmd: WaitCmd) -> Result<Call> {
    let WaitCmd::Wait {
        rooms,
        timeout,
        only,
        from,
        peek,
        json: false,
    } = cmd
    else {
        return Err(unsupported(&command_name()));
    };
    let (timeout, clamped) = super::wait::effective_timeout(timeout);
    if clamped {
        eprintln!("klatch wait: timeout clamped to {timeout}s (the most one call may wait)");
    }
    Ok(Call::Wait {
        rooms,
        timeout,
        only,
        from,
        peek,
    })
}

/// The name of a command for a refusal: its first word, from the command line the user typed.
fn command_name() -> String {
    std::env::args()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .unwrap_or_else(|| "this command".into())
}

#[cfg(test)]
mod tests;

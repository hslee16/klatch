//! A worker's command over the daemon's socket (#2853): which commands the gateway client serves, and an error naming
//! the rest. Nothing here opens the store, so nothing falls back to it.

use super::{ask_refs, claim_target, text_words};
use crate::Cmd;
use crate::args::{MessagingCmd, WorkCmd};
use anyhow::{Result, bail};
use klatch::gateway_cli::{Call, unsupported};
use std::path::Path;

/// Run `cmd` over the daemon socket at `socket`.
pub(crate) fn run(socket: &Path, cmd: Cmd) -> Result<()> {
    let call = match cmd {
        Cmd::Messaging(cmd) => messaging(cmd)?,
        Cmd::Work(cmd) => work(cmd)?,
        _ => return Err(unsupported(&command_name())),
    };
    klatch::gateway_cli::run(socket, call)
}

fn messaging(cmd: MessagingCmd) -> Result<Call> {
    Ok(match cmd {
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
        MessagingCmd::Ask {
            args,
            to,
            scope,
            refs,
            ref_labels,
            ref_snippet_files,
            from_question,
        } => {
            // reading open questions has no wire method
            if from_question.is_some() {
                return Err(unsupported("ask --from-question"));
            }
            let given = ask_refs::given(&refs, &ref_labels, &ref_snippet_files);
            match to {
                Some(member) => {
                    if scope.is_some() {
                        bail!(
                            "--scope goes with a room ask: klatch ask ROOM TEXT --scope S (a dm ask carries no scope)"
                        );
                    }
                    if given {
                        bail!(ask_refs::DM_REFUSAL);
                    }
                    Call::AskTo {
                        member,
                        text: text_words(&args)?,
                    }
                }
                None => {
                    let Some((room, text)) = args.split_first() else {
                        bail!("klatch ask needs a room and text, or --to MEMBER and text");
                    };
                    Call::Ask {
                        room: room.clone(),
                        refs: ask_refs::build_refs(&refs, &ref_labels, &ref_snippet_files)?,
                        text: text_words(text)?,
                        scope,
                    }
                }
            }
        }
        MessagingCmd::Answer { room, number, text } => Call::Answer {
            room,
            number,
            text: text_words(&text)?,
        },
        MessagingCmd::Read { room, peek, count } => Call::Read { room, peek, count },
        MessagingCmd::History { room, last, since } => Call::History { room, last, since },
        MessagingCmd::Who { room, all } => Call::Who { room, all },
        _ => return Err(unsupported(&command_name())),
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
        WorkCmd::Release { room, path, note } => Call::Release { room, path, note },
        _ => return Err(unsupported(&command_name())),
    })
}

/// The name of a command for a refusal: its first word, from the command line the user typed.
fn command_name() -> String {
    std::env::args()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .unwrap_or_else(|| "this command".into())
}

//! `klatch hook` for a keyless worker (#2853): what only this side can know (the hook input, where its paths really
//! are, the running background work) is read here, and the daemon's `hook` method does the rest for the member of the
//! worker's credential. `--checkpoint`, `--passive-claims`, `--pre-edit-warn` and `--pre-edit-claims` are not served.

use super::agents::{HookArgs, inside_subagent};
use super::machine_status::background_counts;
use super::stop_warn;
use super::tool_input::tool_input;
use anyhow::Result;
use klatch::domain::hook_output_json;
use klatch::gateway_cli::HookAnswer;
use klatch::member::Unreadable;
use serde_json::{Value, json};
use std::path::Path;

const SERVED: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PostToolUse",
    "PreToolUse",
    "Stop",
    "SubagentStop",
    "SessionEnd",
];

pub(super) fn run(socket: &Path, args: &HookArgs) -> Result<()> {
    // `--owed` only reads, and the daemon has no method for that alone: sending the Stop would act
    if args.owed {
        return Ok(());
    }
    let (input, unreadable) = klatch::member::hook_stdin();
    let event = args.event.as_deref();
    let ask = |params: Value| klatch::gateway_cli::hook(socket, params);
    match event {
        Some("SessionEnd") => {
            if let Some(why) = unreadable {
                eprintln!("klatch: {}", why.why());
            }
            ask(json!({"event": "SessionEnd"}))?;
        }
        Some("PreToolUse") => pre_tool_use(socket, args, (input.as_ref(), unreadable))?,
        Some("SubagentStop") => {
            let line = stop_warn::subagent_output(input.as_ref(), args.stop_warn);
            ask(json!({"event": "SubagentStop"}))?;
            print_stop("SubagentStop", line, unreadable);
        }
        // a subagent's tool call fires the hook as its parent: it is shown nothing and nothing moves (#493)
        _ if input.as_ref().is_some_and(inside_subagent) => {}
        Some("Stop") => {
            let (tasks, crons) = input.as_ref().map_or((0, 0), background_counts);
            let mut params = json!({
                "event": "Stop",
                "waiting": tasks + crons > 0,
                "machine_status": args.machine_status,
            });
            // sent only when asked for
            if args.stop_warn {
                params["stop_warn"] = json!(true);
            }
            let (answer, older) = ask_older(params, ask)?;
            let owed = answer
                .notice
                .iter()
                .flat_map(|n| n.lines())
                .map(str::to_string);
            let owed = owed.chain(older);
            let warning = stop_warn::output(input.as_ref(), args.stop_warn);
            let line = stop_warn::with_lines(warning, owed.collect());
            print_stop("Stop", line, unreadable);
        }
        _ => digest(socket, args, (input.as_ref(), unreadable))?,
    }
    Ok(())
}

fn pre_tool_use(
    socket: &Path,
    args: &HookArgs,
    (input, unreadable): (Option<&Value>, Option<Unreadable>),
) -> Result<()> {
    if let Some(why) = unreadable {
        let line = format!(
            "[klatch] could not check claims ({}); this call was not checked against other members' claims",
            why.why()
        );
        print!("{}", hook_output_json("PreToolUse", &line, Some(&line)));
        return Ok(());
    }
    // the warning before an edit is its own entry, not served here; the blocking hook is the other
    let Some(call) = input.filter(|_| !args.pre_edit_warn).and_then(tool_input) else {
        return Ok(());
    };
    let (targets, command) = super::hook_tool::judged_words(&call);
    let answer = klatch::gateway_cli::hook(
        socket,
        json!({
            "event": "PreToolUse",
            "tool": call.tool, "targets": targets, "command": command, "cwd": call.cwd,
        }),
    )?;
    if let Some(reason) = answer.block {
        eprintln!("{reason}");
        std::process::exit(2);
    }
    if !answer.context.is_empty() {
        print!("{}", hook_output_json("PreToolUse", &answer.context, None));
    }
    Ok(())
}

/// The end of a turn adds nothing to the context: the stop warning, else an unread input, is told to the human.
fn print_stop(event: &str, line: Option<String>, unreadable: Option<Unreadable>) {
    if let Some(line) = line {
        print!("{line}");
    } else if let Some(why) = unreadable {
        print!("{}", hook_output_json(event, "", Some(&unread_line(why))));
    }
}

fn unread_line(why: Unreadable) -> String {
    format!(
        "[klatch] could not read the hook input ({}); what this hook takes from it was skipped",
        why.why()
    )
}

fn digest(
    socket: &Path,
    args: &HookArgs,
    (input, unreadable): (Option<&Value>, Option<Unreadable>),
) -> Result<()> {
    let event = args.event.as_deref();
    let answer = klatch::gateway_cli::hook(
        socket,
        json!({
            "event": event.filter(|e| SERVED.contains(e)),
            "source": input.and_then(|i| i.get("source")?.as_str()).filter(|s| s.len() <= 32),
            "board": args.board,
            "no_join": args.no_join,
            "bin": klatch::domain::model_bin_here().ok(),
            "machine_status": args.machine_status,
        }),
    )?;
    let (mut text, mut notice) = (answer.context, answer.notice);
    if let Some(why) = unreadable {
        let line = unread_line(why);
        append_line(&mut text, &line);
        append_line(notice.get_or_insert_default(), &line);
    }
    if args.bare_context {
        print!("{}", klatch::domain::bare_context_json(&text));
        return Ok(());
    }
    if args.plain_text {
        print!("{text}");
        return Ok(());
    }
    match event {
        Some(e) => print!("{}", hook_output_json(e, &text, notice.as_deref())),
        None => print!("{text}"),
    }
    Ok(())
}

fn append_line(text: &mut String, line: &str) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
}

/// The params a released daemon may not know. It refuses the whole hook over one, so the hook is asked again without
/// it (#3370). Only a param the hook still does its job without belongs here.
const NEWER_PARAMS: [&str; 1] = ["stop_warn"];

/// `ask`, and once more without the newer params when the daemon refuses `params`; the line says what was left out.
/// A daemon reads the params before it does anything, so the refused call changed nothing.
fn ask_older(
    mut params: Value,
    mut ask: impl FnMut(Value) -> Result<HookAnswer>,
) -> Result<(HookAnswer, Option<String>)> {
    let refusal = match ask(params.clone()) {
        Ok(answer) => return Ok((answer, None)),
        Err(e) => e,
    };
    let bad_params = matches!(
        refusal.downcast_ref(),
        Some(klatch::client::Error::Api(a)) if a.code == "invalid_params"
    );
    let dropped: Vec<&str> = NEWER_PARAMS
        .into_iter()
        .filter(|k| {
            bad_params
                && params
                    .as_object_mut()
                    .is_some_and(|p| p.remove(*k).is_some())
        })
        .collect();
    if dropped.is_empty() {
        return Err(refusal);
    }
    let note = format!(
        "[klatch] the daemon is older than this command and does not know {}; the hook ran without it",
        dropped.join(", ")
    );
    Ok((ask(params)?, Some(note)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use klatch::client::{ApiError, Error};

    /// A daemon that refuses any params holding a name in `unknown`, as one older than that param does.
    fn older<'a>(
        unknown: &'a [&str],
        seen: &'a mut Vec<Value>,
    ) -> impl FnMut(Value) -> Result<HookAnswer> + 'a {
        move |p: Value| {
            seen.push(p.clone());
            if unknown.iter().any(|k| p.get(k).is_some()) {
                return Err(refused("invalid_params"));
            }
            Ok(HookAnswer {
                context: "ran".into(),
                notice: None,
                block: None,
            })
        }
    }

    fn refused(code: &str) -> anyhow::Error {
        anyhow::Error::new(Error::Api(ApiError {
            code: code.into(),
            message: "no".into(),
            refusals: Vec::new(),
        }))
    }

    #[test]
    fn a_daemon_older_than_a_param_still_runs_the_hook_without_it_and_it_is_said() {
        let mut seen = Vec::new();
        let params = json!({"event": "Stop", "waiting": true, "stop_warn": true});
        let (answer, note) = ask_older(params, older(&["stop_warn"], &mut seen)).unwrap();
        assert_eq!(answer.context, "ran");
        assert_eq!(seen[1], json!({"event": "Stop", "waiting": true}));
        let note = note.unwrap();
        assert!(
            note.contains("older") && note.contains("stop_warn"),
            "{note}"
        );
    }

    #[test]
    fn a_daemon_that_knows_the_params_is_asked_once_and_nothing_is_said() {
        let mut seen = Vec::new();
        let params = json!({"event": "Stop", "stop_warn": true});
        let (_, note) = ask_older(params, older(&[], &mut seen)).unwrap();
        assert_eq!((seen.len(), note), (1, None));
    }

    #[test]
    fn a_refusal_that_no_newer_param_explains_is_returned_as_it_came() {
        for (params, code, asked) in [
            (json!({"event": "Stop"}), "invalid_params", 1),
            (
                json!({"event": "Stop", "stop_warn": true}),
                "identity.refused",
                1,
            ),
            (
                json!({"event": "Stop", "stop_warn": true}),
                "invalid_params",
                2,
            ),
        ] {
            let mut calls = 0;
            let answer = ask_older(params.clone(), |_| {
                calls += 1;
                Err(refused(code))
            });
            let e = answer.err().unwrap();
            assert!(e.to_string().contains("no"), "{e}");
            assert_eq!(calls, asked, "{params} {code}");
        }
    }
}

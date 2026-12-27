//! `klatch hook` for a keyless worker (#2853): what only this side can know (the hook input, where its paths really
//! are, the running background work) is read here, and the daemon's `hook` method does the rest for the member of the
//! worker's credential. `--checkpoint`, `--passive-claims`, `--pre-edit-warn` and `--pre-edit-claims` are not served.

use super::agents::{HookArgs, inside_subagent};
use super::machine_status::background_counts;
use super::stop_warn;
use super::tool_input::tool_input;
use anyhow::Result;
use klatch::domain::hook_output_json;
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
            // sent only when asked for: a daemon that does not know the param refuses the whole hook
            if args.stop_warn {
                params["stop_warn"] = json!(true);
            }
            let owed = ask(params)?.notice;
            let owed = owed.iter().flat_map(|n| n.lines().map(str::to_string));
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

//! The daemon's side of the `hook` method (#2853). The member is the connection's: no parameter names one, and an
//! unknown parameter is refused. Every string is bounded before it is used, no path is ever opened or resolved (the
//! caller resolves its own), and what is returned is bounded by the hook budgets.

use super::{SessionStart, digest_text, end_session, owed_lines, session_level, session_start};
use crate::domain::{
    Asker, Claim, Error, Held, MachineClass, Principal, Result, StartSource, ToolCall, ToolVerdict,
    judge_tool, valid_name,
};
use crate::gateway::{Direct, Gateway, Transport};
use crate::session::HookParams;
use crate::store::Store;
use serde::Deserialize;
use serde_json::{Value, json};

/// The longest name of the caller's binary: a path.
const MAX_BIN: usize = 1024;
const MAX_TOOL: usize = 128;
const MAX_TARGETS: usize = 64;
const MAX_PATH: usize = 4096;
/// Judging a command is words times claims on the thread that owns the store, so it is bounded well under a frame.
const MAX_COMMAND: usize = 32 * 1024;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Debug)]
pub(crate) enum Event {
    SessionStart,
    UserPromptSubmit,
    PostToolUse,
    PreToolUse,
    Stop,
    SubagentStop,
    SessionEnd,
}

impl Event {
    fn word(self) -> &'static str {
        match self {
            Event::SessionStart => "SessionStart",
            Event::UserPromptSubmit => "UserPromptSubmit",
            Event::PostToolUse => "PostToolUse",
            Event::PreToolUse => "PreToolUse",
            Event::Stop => "Stop",
            Event::SubagentStop => "SubagentStop",
            Event::SessionEnd => "SessionEnd",
        }
    }
}

impl HookParams {
    fn check(&self) -> Result<()> {
        let bad = |what: &'static str| Err(Error::Invalid(what.into()));
        if self.board.as_deref().is_some_and(|b| !valid_name(b)) {
            return bad("the hook's board is out of bounds");
        }
        // printed into the caller's own context, where a line break would start a line of its own
        let odd = |b: &str| b.len() > MAX_BIN || b.chars().any(char::is_control);
        if self.bin.as_deref().is_some_and(odd) {
            return bad("the hook's bin is out of bounds");
        }
        let over = |v: &Option<String>, max: usize| v.as_ref().is_some_and(|v| v.len() > max);
        if over(&self.tool, MAX_TOOL)
            || over(&self.command, MAX_COMMAND)
            || over(&self.cwd, MAX_PATH)
        {
            return bad("the hook's tool call is out of bounds");
        }
        if self.targets.len() > MAX_TARGETS || self.targets.iter().any(|t| t.len() > MAX_PATH) {
            return bad("the hook's targets is out of bounds");
        }
        Ok(())
    }
}

/// What one hook says: text for the model, a line for the human, and why a tool call must not run.
#[derive(Default)]
struct Answer {
    context: String,
    notice: Option<String>,
    block: Option<String>,
}

/// Render the hook `p` for `who`. `join` joins the lobby, judged by the harness of the connection.
pub(crate) fn serve<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    p: &HookParams,
    join: &dyn Fn(&str) -> Result<()>,
) -> Result<Value> {
    p.check()?;
    let t = Direct::over(g, who.clone());
    let a = render(&t, (who.member.as_str(), g.now()), p, join)?;
    Ok(json!({ "context": a.context, "notice": a.notice, "block": a.block }))
}

fn render(
    t: &dyn Transport,
    (me, now): (&str, i64),
    p: &HookParams,
    join: &dyn Fn(&str) -> Result<()>,
) -> Result<Answer> {
    let mut a = Answer::default();
    match p.event {
        Some(Event::SessionEnd) => end_session(t)?,
        Some(Event::PreToolUse) => pre_tool_use(t, (me, now), p, &mut a)?,
        // a turn that ends records that, and adds nothing to the context
        Some(Event::Stop) => {
            let _ = t.record_stop(usize::from(p.waiting), 0);
            if p.machine_status {
                let class = if p.waiting {
                    MachineClass::Parked
                } else {
                    MachineClass::Idle
                };
                let _ = t.set_machine_status(class.word());
            }
            let _ = t.record_hook_run("Stop", 0);
            if p.stop_warn {
                let lines = owed_lines(t, me);
                a.notice = (!lines.is_empty()).then(|| lines.join("\n"));
            }
        }
        Some(Event::SubagentStop) => {
            let _ = t.record_hook_run("SubagentStop", 0);
        }
        event => {
            if event == Some(Event::PostToolUse) && p.machine_status {
                let _ = t.set_machine_status(MachineClass::Working.word());
            }
            let _ = t.sign_of_life();
            if event == Some(Event::SessionStart) {
                let bin = p.bin.clone().unwrap_or_else(|| "klatch".into());
                (a.context, a.notice) = session_start(&SessionStart {
                    t,
                    me,
                    now,
                    source: p.source.as_deref().and_then(StartSource::parse),
                    board: p.board.as_deref(),
                    no_join: p.no_join,
                    bin: &|| Ok(bin.clone()),
                    join,
                })?;
            } else {
                let prompt = event == Some(Event::UserPromptSubmit);
                a.context = digest_text(&t.digest_with(false)?, session_level(t, me), prompt);
            }
            let _ = t.record_hook_run(event.map_or("hook", Event::word), a.context.len());
        }
    }
    Ok(a)
}

/// The blocking hook over the claims of every room the member can read. Paths are compared as text: a claim's path is
/// not resolved on this machine, so a claim made on a symlink is matched only as it was written.
fn pre_tool_use(
    t: &dyn Transport,
    (me, now): (&str, i64),
    p: &HookParams,
    a: &mut Answer,
) -> Result<()> {
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    let (tool, command, cwd) = (text(&p.tool), text(&p.command), text(&p.cwd));
    if tool.is_empty() {
        return Ok(());
    }
    let mut held = Vec::new();
    for room in t.rooms()? {
        // a room this member may not read has no claims it can be judged by
        let claims: Vec<Claim> = t.claims(&room).unwrap_or_default();
        held.extend(claims.into_iter().map(|claim| Held {
            room: room.clone(),
            claim,
        }));
    }
    let scope = t.scope()?.unwrap_or_default();
    let verdict = judge_tool(
        &ToolCall {
            tool: &tool,
            targets: &p.targets,
            command: &command,
            cwd: &cwd,
        },
        &Asker {
            member: me,
            scope: &scope,
            now,
        },
        &held,
    );
    match verdict {
        ToolVerdict::Allow => {}
        ToolVerdict::Warn(w) => {
            let _ = t.record_hook_run("PreToolUse", w.len());
            a.context = w;
        }
        ToolVerdict::Block(reason) => a.block = Some(reason),
    }
    Ok(())
}

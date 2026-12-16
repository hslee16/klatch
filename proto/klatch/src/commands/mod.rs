//! Running one command: each `klatch <command>` handled through any transport.

use super::*;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod agents;
mod ask_refs;
mod briefing;
mod capped;
mod checkpoint;
mod digest_cost;
mod find;
mod gone;
mod hook_start;
mod hook_tool;
mod machine_status;
mod messaging;
mod never_read;
pub(crate) mod over_gateway;
mod passive;
mod pre_edit;
mod questions;
mod stop_warn;
mod summary_main;
mod tool_input;
mod wait;
mod work;

use agents::*;
use briefing::*;
use capped::*;
use digest_cost::*;
use find::*;
use hook_start::*;
use hook_tool::*;
use messaging::*;
use pre_edit::*;
use tool_input::*;
use wait::*;
pub(crate) use work::claim_target;
use work::*;

/// The most text read from stdin for one message: far above any post cap (the gateway refuses what is too long),
/// and a bound so a stuck pipe cannot grow memory without limit.
const STDIN_TEXT_MAX: u64 = 1 << 20;

/// The text of a message from the words of its argument. A lone `-` means "read the text from stdin" (#2247), so
/// private text need not be a process argument, which other users of the machine can see with `ps`. One trailing
/// newline is dropped (the one `echo` or an editor adds). Any other words are joined with spaces, as before.
pub(crate) fn text_words(words: &[String]) -> Result<String> {
    if words.len() != 1 || words[0] != "-" {
        return Ok(words.join(" "));
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(STDIN_TEXT_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("could not read the text from stdin"))?;
    if bytes.len() as u64 > STDIN_TEXT_MAX {
        bail!("the text on stdin is over {STDIN_TEXT_MAX} bytes");
    }
    let mut text =
        String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("the text on stdin is not UTF-8"))?;
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    if text.trim().is_empty() {
        bail!("the text on stdin was empty: pipe the text in, or give it as arguments");
    }
    Ok(text)
}

/// The room every session joins at session start unless told not to.
pub(crate) const DEFAULT_ROOM: &str = "lobby";

/// What a command handler knows about the caller and the moment: the transport, who it is, the client clock (used
/// only for display) and the harness session id a hook was started for.
pub(crate) struct Ctx<'a> {
    pub t: &'a dyn Transport,
    pub me: &'a str,
    pub now: i64,
    pub stdin_session: Option<&'a str>,
    /// The name was found from the coding session, not typed.
    pub discovered: bool,
    /// The whole input of a hook (a tool call for `PreToolUse`).
    pub stdin: Option<&'a serde_json::Value>,
    /// Why the hook's input could not be read, when it could not; `stdin` then holds only its top-level ids (#2384).
    pub unreadable: Option<klatch::member::Unreadable>,
}

/// Dispatch one command through any transport. Each family of commands has its own handler.
pub(crate) fn run(ctx: &Ctx, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Messaging(cmd) => run_messaging(ctx, cmd),
        Cmd::Wait(cmd) => run_wait(ctx, cmd),
        Cmd::Work(cmd) => run_work(ctx, cmd),
        Cmd::Agents(cmd) => run_agents(ctx, cmd),
        _ => unreachable!("handled before dispatch"),
    }
}

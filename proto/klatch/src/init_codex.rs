//! `klatch init --codex` (#782): install klatch's synchronous hooks into Codex's `hooks.json`, with the same consent and
//! diff as the Claude Code installer. The wake hook is never written (Codex skips async hooks, RESEARCH-NOTES 49.7);
//! the trust record is never written either (klatch cannot, and never passes `--dangerously-bypass-hook-trust`), so the
//! run ends by telling the human to review the hooks in `/hooks`.

use crate::init::{self, Io, Options, Places, Plan};
use anyhow::{Context, bail};
use klatch::domain::shown_path;

/// The flag that makes the member come from the hook's own session id and working directory (#341).
const MODE: &str = "--codex";

/// What `init --codex` says after it has written, or found nothing to write.
const TRUST_STEP: &str = "Codex runs a hook only after you review it: open Codex and trust these in /hooks. klatch cannot write that record and never passes --dangerously-bypass-hook-trust, so until you do, Codex skips them (silently in `codex exec`).
";

/// Options that only mean something for Claude Code's settings.
fn refuse_claude_only(options: &Options) -> anyhow::Result<()> {
    let claude_only = [
        (options.scope.is_some(), "--scope"),
        (options.no_session_end, "--no-session-end"),
        (options.enforce != init::Switch::Keep, "--enforce"),
        (options.wake != init::Switch::Keep, "--wake"),
        (options.checkpoint != init::Switch::Keep, "--checkpoint"),
        (
            options.passive_claims != init::Switch::Keep,
            "--passive-claims",
        ),
        (
            options.machine_status != init::Switch::Keep,
            "--machine-status",
        ),
        (options.stop_warn != init::Switch::Keep, "--stop-warn"),
        (options.stop_mail != init::Switch::Keep, "--stop-mail"),
        (options.wake_inbox != init::Switch::Keep, "--wake-inbox"),
        (
            options.pre_edit_warn != init::Switch::Keep,
            "--pre-edit-warn",
        ),
        (
            options.pre_edit_claims != init::Switch::Keep,
            "--pre-edit-claims",
        ),
        (
            options.ensure_receivers != init::Ensure::Keep,
            "--ensure-receivers",
        ),
    ];
    if let Some((_, flag)) = claude_only.iter().find(|(set, _)| *set) {
        bail!(
            "{flag} is for Claude Code's settings; with --codex klatch writes only Codex's hooks.json (the synchronous hooks, never the wake or claim hooks)"
        );
    }
    Ok(())
}

/// Run `init --codex`: ask (unless `--yes`), show the diff of `<CODEX_HOME>/hooks.json`, write on a yes.
pub fn run(options: &Options, io: &mut Io, places: &Places) -> anyhow::Result<()> {
    refuse_claude_only(options)?;
    let path = places
        .codex_home
        .context("neither CODEX_HOME nor HOME is set, so the Codex directory cannot be found")?
        .join("hooks.json");
    if options.uninstall {
        return init::remove_from(options.yes, io, vec![("codex", path)]);
    }
    let bin = places
        .bin
        .to_str()
        .context("the path of this binary is not valid text")?;
    let board = io.choose_board(options)?;
    let join = io.on_unless(
        options.no_lobby,
        options.yes,
        "Join every new Codex session to the default lobby automatically?",
    )?;
    let existing = init::read_settings(&path)?;
    let merged = init::merge_commands(existing.as_ref(), |event| {
        init::command_with(bin, MODE, event, (board.as_deref(), join))
    })
    .map_err(|e| anyhow::anyhow!("{}: {e}; nothing was written", shown_path(&path)))?;
    init::apply(
        Plan {
            label: "codex",
            path,
            existing,
            merged,
        },
        options.yes,
        io,
    )?;
    write!(io.out, "{TRUST_STEP}")?;
    // the wake line is the Codex row of the harness table, the same text doctor prints (#2324)
    writeln!(
        io.out,
        "The wake watcher is not installed for Codex: {}.",
        klatch::harness::wake_row("codex").note
    )?;
    Ok(())
}

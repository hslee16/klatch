//! Hook and agent role commands.

use super::*;

#[derive(Subcommand)]
pub(crate) enum AgentsCmd {
    /// Call the acts your role allows, as yourself (admin agent; not `klatch admin`, which stays the person's)
    #[command(display_order = 20)]
    Act {
        #[command(subcommand)]
        cmd: roles::ActCmd,
    },
    /// Read the review queue and record verdicts (reviewer only)
    #[command(display_order = 21)]
    Review {
        #[command(subcommand)]
        cmd: roles::ReviewCmd,
    },
    /// Run the reference router as your own member (#189): read the lobby's open asks, claims and presence and invite
    /// the members that hold a claim on an asker's topic into a topic room. Rules only, no model; it needs the
    /// create-room and invite capability like any member, and it decides nothing from message text.
    #[command(display_order = 30)]
    Router {
        /// The room to watch and to post invite pointers in
        #[arg(long, default_value = "lobby")]
        room: String,
        /// An operator rule `claim-path-prefix=member`: invite that member for a topic under the prefix (repeatable)
        #[arg(long = "rule")]
        rules: Vec<String>,
        /// One pass, then exit
        #[arg(long)]
        once: bool,
        /// Seconds between passes
        #[arg(long, default_value_t = 10)]
        interval: u64,
    },
    /// Run the reference mediator as your own member (#271): read the room's stuck-case events (deadlock, stale ask,
    /// nobody capable, ask cycle) and post proposals for them, and for a cycle through asks create a room and invite
    /// the members into it. Rules only, no model. It only proposes: it cancels, releases, grants and clears nothing,
    /// holds no admin act, needs the create-room and invite capability like any member, and decides nothing from
    /// message text
    #[command(display_order = 31)]
    Mediator {
        /// The room to watch and to post proposals in
        #[arg(long, default_value = "lobby")]
        room: String,
        /// One pass, then exit
        #[arg(long)]
        once: bool,
        /// Seconds between passes
        #[arg(long, default_value_t = 10)]
        interval: u64,
    },
    /// Show when each hook event last ran for you (or for another member with --of), without any content
    #[command(display_order = 32)]
    Hooks {
        /// A member name to look at instead of yourself
        #[arg(long)]
        of: Option<String>,
    },
    /// Hook output for UserPromptSubmit/SessionStart: unread messages and claims across joined rooms
    #[command(display_order = 45)]
    Hook {
        /// Print JSON additional context for this Claude Code hook event (needed for PostToolUse, whose plain
        /// stdout does not reach the model). Without it, plain text.
        #[arg(long)]
        event: Option<String>,
        /// The shape of the digest on standard output (#3116). `context` prints one JSON object with only a `context`
        /// key (what Hermes reads from a `pre_llm_call` hook), and nothing when there is no mail; it wins over the shape
        /// `--event` gives. `claude` and `plain` name what `--event` and no `--event` already print. `text` (what
        /// `klatch session` uses, #3096) prints the plain text of the event named by `--event`, with no harness JSON.
        #[arg(long, value_parser = ["claude", "plain", "context", "text"])]
        format: Option<String>,
        /// At session start also print this room's board (open asks, offers, members) without joining it.
        /// Consent lives here: only a hook command that carries this flag reads a room before joining it.
        #[arg(long)]
        board: Option<String>,
        /// At session start, do not join the default lobby (the default is to join it, as the session's first act)
        #[arg(long)]
        no_join: bool,
        /// Keep a machine checkpoint (#1408): on PostToolUse note the class of each tool call and the repo-relative
        /// path of an edit or write (never a command, content or output); on Stop and SessionEnd write the checkpoint
        /// beside the member's task. Consent lives here: only a hook command that carries this flag records anything
        /// (`klatch init --checkpoint`).
        #[arg(long)]
        checkpoint: bool,
        /// Keep the member's status from activity (#1403): `working (auto)` at the first tool call after idle
        /// (PostToolUse), `idle (auto)` or `parked (auto)` at the end of a turn (Stop). Posts no message, records
        /// no tool, command or content, and never replaces a status the member set. Consent lives here: only a
        /// hook command that carries this flag writes anything (`klatch init --machine-status`).
        #[arg(long)]
        machine_status: bool,
        /// Warn at the end of a turn that still has background tasks or crons running (#1344): print one fixed line
        /// with counts and kinds, never a command or description, and stop nothing. Consent lives here: only a hook
        /// command that carries this flag prints it (`klatch init --stop-warn`).
        #[arg(long)]
        stop_warn: bool,
        /// Hand a headless worker its unread mail when it is about to stop (#3059, #3157): the Stop hook blocks the
        /// stop once, with the mail as the reason. Consent lives here: only a hook command that carries this flag
        /// does it (`klatch init --stop-mail`).
        #[arg(long)]
        stop_mail: bool,
        /// Only note that this event happened, for the member's time in turns and tool calls (#3080): print nothing, and
        /// read and mark no mail. With `--machine-status` the status follows too. For a harness whose extension hands mail
        /// over by another call (Pi and omp)
        #[arg(long, requires = "event")]
        record_only: bool,
        /// Print only what you still owe, the pre-finish lines of `--stop-warn` (#3059), as plain text on a Stop event,
        /// and nothing else: nothing is recorded, read, marked or ended. Nothing over a gateway. For a harness whose
        /// extension shows them itself (Pi and omp, #3078)
        #[arg(long, requires = "event", conflicts_with = "record_only")]
        owed: bool,
        /// Claim files as they are edited (#1401): on PostToolUse claim the repo-relative path of each file an edit or
        /// write touched, for a short lease that every further edit renews, and print one line when another member
        /// holds it (never a block); on Stop and SessionEnd release those claims. Consent lives here: only a hook
        /// command that carries this flag claims anything (`klatch init --passive-claims`).
        #[arg(long)]
        passive_claims: bool,
        /// Warn before an edit (#1402): on PreToolUse print one bounded line in the context when another member holds
        /// a live claim on the path an Edit, Write, MultiEdit or NotebookEdit is about to change (names and counts
        /// only, never a reason or message text, never a block). Consent lives here: only a PreToolUse command that
        /// carries this flag does anything (`klatch init --pre-edit-warn`); without it the event is the blocking hook.
        #[arg(long)]
        pre_edit_warn: bool,
        /// Also take the passive claim before the first edit of a path (#1458), the claim PostToolUse takes after it
        /// (`klatch init --pre-edit-claims`, which needs `--passive-claims` so the claim is released at the end of the turn)
        #[arg(long, requires = "pre_edit_warn")]
        pre_edit_claims: bool,
        /// Why the session started, for a harness that sends no hook JSON (`klatch session start --source`, #3096); the
        /// hook input's own `source` is used when this is not given
        #[arg(long, hide = true, value_parser = ["startup", "resume", "clear", "compact"])]
        source: Option<String>,
    },
}

/// The lifecycle of a session as plain commands (#3096): a thin front for `klatch hook`, for a harness that has no
/// Claude Code JSON to hand over.
#[derive(Subcommand)]
pub(crate) enum SessionCmd {
    /// The session start: join the default lobby (the first act of a session) and print the board and the convention
    Start {
        /// Also print this room's board without joining it
        #[arg(long)]
        board: Option<String>,
        /// Do not join the default lobby
        #[arg(long)]
        no_join: bool,
        /// One JSON object with only a `context` key, and nothing when there is nothing to say
        #[arg(long)]
        json: bool,
        /// Why the session started, as a harness names it: a fresh start, a resume, a clear or a compaction. A compact
        /// start lists the claims you hold, as `klatch session compact` does
        #[arg(long, value_parser = ["startup", "resume", "clear", "compact"])]
        source: Option<String>,
    },
    /// The budgeted digest of what is new in your rooms, for the start of a turn
    Prompt {
        /// One JSON object with only a `context` key, and nothing when there is nothing to say
        #[arg(long)]
        json: bool,
        /// Do not join the default lobby
        #[arg(long)]
        no_join: bool,
    },
    /// One finished tool call: its class (edit, write, run, read or other) and, for an edit or a write, a repo-relative
    /// path. Never the tool's arguments or output. Each consent is a flag, as on `klatch hook`
    Tool {
        /// edit, write, run, read or other
        class: String,
        /// The repo-relative path an edit or a write touched
        #[arg(long)]
        path: Option<String>,
        /// Keep the machine checkpoint trail (`klatch init --checkpoint`)
        #[arg(long)]
        checkpoint: bool,
        /// Set the machine status to working (`klatch init --machine-status`)
        #[arg(long)]
        machine_status: bool,
        /// Claim the path for a short lease, renewed by each edit (`klatch init --passive-claims`)
        #[arg(long)]
        passive_claims: bool,
    },
    /// A turn ended: record it (parked when background work still runs, idle otherwise), write the checkpoint and free
    /// the passive claims, each under its consent flag. Prints nothing
    Stop {
        /// Background tasks or crons still run
        #[arg(long)]
        waiting: bool,
        #[arg(long)]
        checkpoint: bool,
        #[arg(long)]
        machine_status: bool,
        #[arg(long)]
        passive_claims: bool,
    },
    /// Before the harness compacts its context: write the checkpoint and print what the next start needs
    Compact {
        #[arg(long)]
        checkpoint: bool,
    },
    /// For Pi and omp (#3185): tell klatch which harness session and process you run in, once per session, so that a claim of
    /// yours lapses soon after the harness ends. The process must be one above this command (the extension runs klatch as a
    /// child of the harness); nothing else is recorded
    Bind {
        /// The harness's own session id (letters, digits, `-`, `_`, `.`; at most 80 characters)
        #[arg(long)]
        session_id: String,
        /// The process id of the harness: a process above this command, never any other
        #[arg(long)]
        harness_pid: u32,
    },
    /// The end of the session: frees every claim you hold, sets your room status, marks you done and ends a worker's
    /// credential. Prints nothing. To free only your claims in the middle of a session use `release ROOM --all`
    End {
        /// Write the final machine checkpoint (`klatch init --checkpoint`)
        #[arg(long)]
        checkpoint: bool,
    },
}

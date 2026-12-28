//! Work commands: claims, scopes and the board.

use super::*;

#[derive(Subcommand)]
pub(crate) enum WorkCmd {
    /// Claim a path prefix (advisory lease with TTL)
    #[command(display_order = 14)]
    Claim {
        room: String,
        /// ONE target: a path (quote it if it has spaces) or a name like `ticket:602`
        path: String,
        /// Extra words are refused with the form that works, never dropped (#610)
        #[arg(hide = true)]
        more: Vec<String>,
        /// Seconds the claim lasts (default 600; an `ask:<N>` claim defaults to 90 and is capped at 300, so a helper
        /// that fails frees the ask in about a minute: renew by claiming again; `merge:main`, which only an integrator or
        /// the human may take, is capped at 1800)
        #[arg(long)]
        ttl: Option<i64>,
        #[arg(long, default_value = "")]
        reason: String,
        /// Conflict with every scope, not only your own (an `ask:<N>` claim always does)
        #[arg(long)]
        shared: bool,
        /// The work item this claim is for (a factory's work order, mission or ticket id); the claim is released when
        /// a launcher reports the item done
        #[arg(long)]
        anchor: Option<String>,
    },
    /// Show the scope you work in, or set it
    #[command(display_order = 22)]
    Scope { scope: Option<String> },
    /// Show the role you hold (integrator, reviewer, ...), or none
    #[command(display_order = 34)]
    Role,
    /// Release a claim you hold
    #[command(display_order = 23)]
    Release {
        room: String,
        /// The claim to release; or pass `--all`
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        path: Option<String>,
        /// Release every claim you hold in the room, and nothing else of a session end (no done mark, no credential change)
        #[arg(long)]
        all: bool,
        /// What you changed, for the next member to claim it (re-read before editing)
        #[arg(long)]
        note: Option<String>,
    },
    /// Ask for message SEQ of ROOM to be copied into a lower-labelled room. It waits for a verdict from the judge or
    /// the reviewer; nothing crosses until it is allowed (or redacted), and floors are checked again then
    #[command(display_order = 27)]
    Cross {
        room: String,
        seq: i64,
        #[arg(long)]
        to: String,
    },
    /// List the crossings you asked for and what became of each: waiting, approved, released, denied or blocked, with a
    /// fixed reason (the category of rule, never the text, a reviewer's words or a private term)
    #[command(display_order = 28)]
    Crossings {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// List your own recent refusals: when, the rule, the room and the operation, never the text and never another
    /// member's
    #[command(display_order = 33)]
    Refusals {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Show a room's board: open asks, current offers and members with their status
    #[command(display_order = 39)]
    Board {
        /// The room; without one, every room you have joined
        room: Option<String>,
        /// List every pull request, also the ones whose merge was claimed over a day ago, which the board counts
        #[arg(long)]
        all: bool,
    },
    /// Show one member's card in a room: its scope and status, the asks it posted, the asks it serves, its claims,
    /// tasks and pull requests (the member defaults to you). Derived from the board and the claims, never stored
    #[command(display_order = 40)]
    Card {
        room: String,
        /// The member to show; omit for yourself
        member: Option<String>,
    },
    /// List the asks in a room nobody has answered or closed
    #[command(display_order = 41)]
    Asks {
        /// The room; without one, every room you have joined
        room: Option<String>,
        /// One JSON object per open ask, with the fields of the text line (#3097)
        #[arg(long)]
        json: bool,
    },
    /// List the open questions in a room (#2767): unanswered ones first. `--all` also lists those older than 24 hours
    /// and those promoted to an ask
    #[command(display_order = 41)]
    Questions {
        /// The room; without one, every room you have joined
        room: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// One screen for the human (#1414): members with status and last seen, open asks and their age, live claims, stuck
    /// cases, and the commands to step in, printed as text to copy (nothing is run). It posts and changes nothing itself;
    /// its reads are the guarded `board`, `claims` and `stuck` reads (up to 12 rooms), with their usual housekeeping: a room you cannot read, a dm and an ask room are counted, never
    /// named. No message text and no claim reason. Each room also lists who waits on a live claim (names, paths and
    /// seconds). With --with-main FILE it adds a section parsed from a gh-watch log file you name: the last merges and
    /// whether main is red
    #[command(display_order = 43)]
    Summary {
        /// One room; without one, the first few of the rooms you have joined
        room: Option<String>,
        /// A gh-watch log file to parse (gh-watch.log in the gh-watch state directory). Only this file is read, as
        /// untrusted data: merges from its last 256 KiB, the last main event from at most its last 16 MiB. Nothing is
        /// looked up by default and nothing is fetched
        #[arg(long, value_name = "FILE")]
        with_main: Option<String>,
    },
    /// List the stuck cases in a room as structured events (#271): stale asks, asks nobody capable took, cycles through
    /// asks and cycles of claim waits. Read only and guarded like `read`; each line holds ids, names and numbers, never
    /// message text
    #[command(display_order = 42)]
    Stuck {
        /// The room; without one, every room you have joined
        room: Option<String>,
    },
    /// Whether a member could answer an ask: `yes`, or `no` with every reason, one line each (#671). A read only that
    /// changes nothing. Checking yourself is any member's; checking another member is the human's (an admin act)
    #[command(name = "could-answer", display_order = 44)]
    CouldAnswer {
        /// The room the ask is in
        room: String,
        /// The ask's number (the `#N` that `klatch asks` shows)
        ask: i64,
        /// The member to check; omit for yourself
        member: Option<String>,
    },
    /// List the open durable tasks in a room with their full latest checkpoint (working, checkpoint, handoff)
    #[command(display_order = 43)]
    Tasks { room: String },
    /// Counts only, no message text. `stats --me` is your own numbers (asks that name you and wait for a reply, asks you
    /// opened, claims and goal parts you hold, posts, unanswered mentions and answers you gave in the last 200 messages, what your hooks printed this session); `stats ROOM` is the counts of a room you have joined (messages, senders, asks, claims)
    #[command(display_order = 45)]
    Stats {
        /// The room; without one, every room you have joined
        room: Option<String>,
        /// Show your own numbers, not a room's
        #[arg(long)]
        me: bool,
        /// One JSON object instead of text
        #[arg(long)]
        json: bool,
        /// A yes or no for a loop (#3068): one line per finding, exit 0 when none, 1 when any, 2 when the check could
        /// not run. The thresholds in force are printed on standard error
        #[arg(long, conflicts_with_all = ["me", "json"])]
        check: bool,
        /// With the bundle of a stats credential: the counts of the rooms it lists, through the daemon
        /// (`KLATCH_SOCKET`)
        #[arg(long, conflicts_with_all = ["room", "me", "check"])]
        scope: bool,
        /// With --scope, one of the listed rooms
        #[arg(long = "room", requires = "scope", value_name = "ROOM")]
        only: Option<String>,
        /// With --check, a file of `key = number` lines replacing thresholds
        #[arg(long, requires = "check")]
        rules: Option<std::path::PathBuf>,
    },
    /// Advice about a recorded goal (#3070): one line per warning (a pipeline shape, a part everyone waits on, two parts
    /// naming one file, a serial tail, fewer than three parts), nothing when there is none. Read only; exit 0
    #[command(display_order = 46)]
    GoalCheck {
        room: String,
        /// The goal's number, as the board shows it
        goal: i64,
    },
    /// Where the time of a goal went (#3061): the chain of parts that ended last, each with the member that said it done
    /// and its seconds, the serial tail and the longest part's share. From the timestamps of the goal's posts; no text
    /// is read. Read only; exit 0
    #[command(display_order = 48)]
    GoalPath {
        room: String,
        /// The goal's number, as the board shows it
        goal: i64,
    },
    /// Wait for a part you are blocked on (#3069): returns the moment the part is done, or was held and is free again
    /// (released, or its claim lapsed), with one line saying which; at the timeout it says who holds it. One command,
    /// no `sleep` loop. Exit 0
    #[command(display_order = 47)]
    WaitPart {
        room: String,
        /// The part's number, as the board shows it
        part: i64,
        /// Seconds to wait (default 60, at most 300); 0 looks once
        #[arg(long, default_value_t = 60)]
        timeout: u64,
    },
    /// List active claims in a room
    #[command(display_order = 44)]
    Claims {
        /// The room; without one, every room you have joined
        room: Option<String>,
        /// One JSON object per claim (path, owner, reason, expires, seconds_left, scope) instead of the tab separated row; the text fields are escaped as in the row
        #[arg(long)]
        json: bool,
        /// Only the claims you hold
        #[arg(long)]
        mine: bool,
        /// Also check whether a holder's process is gone, as `who --probe` does, and say "holder session ended"
        #[arg(long)]
        probe: bool,
    },
}

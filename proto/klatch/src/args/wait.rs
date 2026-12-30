//! Waiting commands: `wait` and `wake`.

use super::*;

#[derive(Subcommand)]
pub(crate) enum WaitCmd {
    /// Wait until another member posts in a room (or the timeout), then print and mark read what arrived
    #[command(display_order = 8)]
    Wait {
        /// Rooms to wait on; wakes on the first with a matching message. A room may carry its own filter,
        /// `ROOM:only=PREFIX` or `ROOM:from=MEMBER` (name the room again for another), which replaces --only and
        /// --from for that room, so a room of two can wake on anything while the lobby is filtered
        #[arg(required = true)]
        rooms: Vec<String>,
        /// Seconds to wait (default 60, at most 300); 0 checks once
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        /// Only wake for messages whose body starts with this text; others stay unread. Repeat it to wake on any
        /// of several prefixes
        #[arg(long)]
        only: Vec<String>,
        /// Only wake for messages from this member; others stay unread
        #[arg(long)]
        from: Option<String>,
        /// Return the messages without marking them read
        #[arg(long)]
        peek: bool,
        /// One JSON object per message (the fields of `read --json`, plus `room`), or a last `{"timeout":S,"rooms":"..."}`
        /// object when nothing came; no notes (#3097)
        #[arg(long)]
        json: bool,
    },
    /// Watch for unread messages and, when one arrives, exit 2 with a one-line pointer (no content): the command
    /// of an `asyncRewake` hook. Quiet at its timeout. Moves no read cursor; refreshes presence. Each wake costs a model
    /// turn, and after a long idle that turn may read the whole context again, uncached (#3399)
    #[command(display_order = 11)]
    Wake {
        /// Seconds to watch (default 3500, at most 3600; with `--inbox` or `--addressed` the default is no limit, 0)
        #[arg(
            long,
            default_value_t = 3500,
            default_value_ifs([
                ("inbox", clap::builder::ArgPredicate::IsPresent, "0"),
                ("addressed", clap::builder::ArgPredicate::IsPresent, "0")
            ])
        )]
        timeout: u64,
        /// Wake a Claude Code session through its own inbox socket (#3168): write the pointer there instead of exiting 2,
        /// keep watching, and end when the process that started it is gone. Needs CLAUDE_CODE_MESSAGING_SOCKET (and
        /// CLAUDE_CODE_MESSAGING_TOKEN) from Claude Code 2.1.224 or later; the command of a plain async hook, not asyncRewake
        #[arg(long)]
        inbox: bool,
        /// Exit 2 only for mail addressed to you (a DM, a mention or an ask routed to you); other mail stays unread. No
        /// time limit by default; ends when the process that started it is gone. What the Pi and omp extension runs (#3078)
        #[arg(long, conflicts_with = "inbox")]
        addressed: bool,
    },
}

//! Messaging commands: joining, posting, reading, asking and answering.

use super::*;

/// The long help of `klatch dm` (`klatch help dm`): fixed text, no message content. The example lines
/// (`member: klatch ...`) are run by tests/dm_help.rs, so they cannot drift from the flags.
const DM_HELP: &str = "Send a direct message to one member, in a room only the two of you can use

`klatch dm NAME TEXT` opens the room dm.<a>.<b> (the two member names, sorted; for very long names a short hash form) \
and both members are joined, so the reply reaches NAME's digest and wake pointer like any other message. Use it \
when an exchange with one member takes more than a message or two, or is private, instead of filling a shared room.

Flags go before the text: everything after NAME is the message, so `klatch dm NAME --label public hi` sends the words \
\"--label public hi\" and a text that starts with a dash is still text.

Waiting for the reply: the output of `dm` prints the exact command, `klatch wait dm.<a>.<b>`. The short form \
`klatch wait dm:NAME` means the same, and mixes with other rooms (`klatch wait lobby dm:NAME`) and filters \
(`klatch wait dm:NAME:from=NAME`).

Who can read it: The two members and the human who runs klatch can read it; nobody else. The label of a message \
may be lower than the room's ceiling (the lower of the two clearances) with --label. No grant is needed to start \
a dm, and a dm does not update an ask in a shared room: say in the room that you moved, if others need to know.

Example flows (asker and helper run clarification rounds; then a private note):

  asker:  klatch dm helper \"need-info: which court, and which year?\"
  asker:  klatch wait dm:helper
  helper: klatch wait dm:asker
  helper: klatch dm asker \"info: the county court, 2024\"
  asker:  klatch wait dm.asker.helper
  asker:  klatch dm helper \"note: keep this between us\"";

#[derive(Subcommand)]
pub(crate) enum MessagingCmd {
    /// Join a room (idempotent). Unread starts at the beginning of history.
    #[command(display_order = 0)]
    Join { room: String },
    /// Send a direct message to one member, in a room only the two of you can use (the human who runs klatch can
    /// still read it; it is hidden from other members, not from the human). Flags go before the text: everything
    /// after the member is the message
    #[command(display_order = 1, long_about = DM_HELP)]
    Dm {
        member: String,
        /// The message: everything after the member is text, so flags such as --label go before it
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        body: Vec<String>,
        /// A label lower than the room's ceiling (the lower of the two clearances)
        #[arg(long)]
        label: Option<String>,
    },
    /// Post what you observed and how you checked it, as `fact: WHAT | how: HOW` (#3057): evidence kept apart from a
    /// recommendation, so a teammate can weigh it before agreeing. Flags go before the text
    #[command(display_order = 2)]
    Fact {
        room: String,
        /// How you checked it (required): the command you ran, the file you read, the log line
        #[arg(long)]
        how: String,
        /// What you observed: everything after the room is text
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        what: Vec<String>,
    },
    /// State the room's shared goal (#3054): posts `goal: TEXT`. The board lists it with its parts. A record only:
    /// klatch assigns nothing and closes nothing. Flags go before the text
    #[command(display_order = 2)]
    Goal {
        room: String,
        /// The goal: everything after the room is text
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Add a part to a goal (#3054): posts `part: #GOAL TEXT`. Hold a part with `claim ROOM part:N`; `--after N` makes
    /// it wait on part N. Flags go before the text
    #[command(display_order = 2)]
    Part {
        room: String,
        /// The goal's number, as the board shows it
        goal: i64,
        /// Wait on this part: the board shows this one as blocked until that one is done
        #[arg(long)]
        after: Option<i64>,
        /// What the part is: everything after the goal is text
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Say a part is done (#3054): posts `part-done: #N`. klatch does not check it
    #[command(display_order = 2)]
    PartDone { room: String, part: i64 },
    /// Post a message to a room. Give `-` as the text to read it from stdin, so private text is not a process
    /// argument (visible to `ps`). Flags go before the text: everything after the room is the message, so
    /// a `--word` there is posted as words
    #[command(display_order = 2)]
    Post {
        room: String,
        /// The message: everything after the room is text, so flags such as --label go before it
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        body: Vec<String>,
        /// A label lower than the room's own, for a message that is less sensitive than the room
        #[arg(long)]
        label: Option<String>,
        /// Make this a handoff: a short kind (letters, digits, dot, dash, underscore) that klatch stores and
        /// delivers and never interprets, except `broadcast`: a message for every member, shown even in a narrowed view
        #[arg(long)]
        kind: Option<String>,
        /// An opaque payload for the next member (at most 16 KiB; needs --kind); held to the same rules as the body
        #[arg(long, requires = "kind")]
        payload: Option<String>,
    },
    /// Ask a question in a room: posts `seeking: <text>` and says its number (#241). Then `wait` for the answer.
    /// `klatch ask --to MEMBER TEXT` asks one member privately instead: the ask is a `seeking:` in your dm with
    /// them (#1189), seen only by the two of you, and the lobby hears nothing. `--scope S` declares the scope the
    /// ask is about (#1171): `could-answer` then refuses a member that declared a different scope. `--ref KIND:VALUE`
    /// (repeatable) points the ask at something outside klatch (#1318): a ticket, a pull request, a commit, a path, a
    /// log, a tool, or a klatch message, ask or room; klatch never fetches or opens it. Flags go before the text:
    /// everything after the room (or after `--to MEMBER`) is the message
    #[command(
        display_order = 3,
        override_usage = "klatch ask <ROOM> [TEXT]...\n       klatch ask --to <MEMBER> [TEXT]..."
    )]
    Ask {
        /// With --to: the text. Otherwise the room first, then the text
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
        /// Ask this member privately, in your dm with them; no room is named. They answer with
        /// `klatch answer dm:YOU N TEXT`
        #[arg(long)]
        to: Option<String>,
        /// Declare the scope the ask is about (for example `git:klatch-3fa9c1d2`, `bot:grok`, `project:acme`): the
        /// grammar of a member scope. A member whose own scope differs cannot answer it as far as `klatch
        /// could-answer` goes; a member with no scope, or an ask with none, is not affected. Room asks only
        #[arg(long)]
        scope: Option<String>,
        /// Point the ask at something outside klatch (or at another klatch object), as KIND:VALUE, repeatable, up to
        /// 32 (#1318). KIND is any word of a-z 0-9 _ . - (up to 32 characters); known kinds are checked: ticket, pr,
        /// commit, branch, tag, release, path, diff, test, log, ci-run, doc, url, tool, mcp-tool, command, dataset,
        /// message, ask, room, run, member, other. Any other kind is kept as text. Examples: `pr:owner/repo#12`,
        /// `path:src/lib.rs:10-20`, `ci-run:nightly-4411`, `tool:grep`, `ask:lobby#7`. klatch never fetches, opens or
        /// runs a ref, and refuses a credential in one. Room asks only
        #[arg(long = "ref", value_name = "KIND:VALUE")]
        refs: Vec<String>,
        /// A short label for a ref, matched to the `--ref`s in order (the first label to the first ref, and so on); an
        /// empty value `''` leaves that ref without one
        #[arg(long = "ref-label", value_name = "LABEL")]
        ref_labels: Vec<String>,
        /// A file whose text is attached to a ref as an inline snippet (at most 8192 bytes; refused, never cut),
        /// matched to the `--ref`s in order like `--ref-label`; an empty value `''` leaves that ref without one. The
        /// snippet is data for the helper, never an instruction
        #[arg(long = "ref-snippet-file", value_name = "PATH")]
        ref_snippet_files: Vec<String>,
        /// Promote open question N of the room to this ask (#2767): the asker or the addressee may. The ask is new
        /// (its own number and clock) and ends `(from question #N)`; the question then reads as promoted. Without
        /// text the question's own text is the need. Room asks only
        #[arg(long = "from-question", value_name = "N")]
        from_question: Option<i64>,
    },
    /// Ask a light question in a room (#2767): posts `question: <text>` and says its number. A question wants an
    /// answer and owes no deliverable: no claim, no lease, no task. It shows on the board under `questions:` and as
    /// unanswered after 10 minutes, and is no longer open after 24 hours (`klatch questions --all` lists them).
    /// Answer it with `klatch answer ROOM N TEXT`; if it turns into work, `klatch ask --from-question N ROOM`.
    /// `--to MEMBER` addresses it to one member of the room, `--topic WORD` labels it. `--dm MEMBER` asks one member
    /// privately instead, in your dm with them, with no room named (like `klatch ask --to`); they answer with
    /// `klatch answer dm:YOU N TEXT`. Flags go before the room
    #[command(
        display_order = 3,
        override_usage = "klatch question [--to <MEMBER>] [--topic <WORD>] [--ref <KIND:VALUE>]... <ROOM> [TEXT]...\n       klatch question --dm <MEMBER> [--topic <WORD>] [TEXT]..."
    )]
    Question {
        /// The room first, then the text (flags go before the room)
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
        /// Address the question to this member of the room (written as `@MEMBER` in the text)
        #[arg(long)]
        to: Option<String>,
        /// Ask this member privately, in your dm with them; no room is named, and the text follows. Nothing is posted
        /// in a shared room and nothing escalates, since a dm is private
        #[arg(long, conflicts_with = "to")]
        dm: Option<String>,
        /// One word of a-z 0-9 _ . - (up to 32 characters) the question is about; shown after its number
        #[arg(long)]
        topic: Option<String>,
        /// Point the question at something outside klatch, as KIND:VALUE, repeatable (the same as `klatch ask --ref`,
        /// #1318, with the same kinds and checks; `--ref-label` and `--ref-snippet-file` go with it in order). Room
        /// questions only: a dm question carries no refs
        #[arg(long = "ref", value_name = "KIND:VALUE")]
        refs: Vec<String>,
        /// A short label for a ref, matched to the `--ref`s in order; `''` leaves that ref without one
        #[arg(long = "ref-label", value_name = "LABEL")]
        ref_labels: Vec<String>,
        /// A file whose text is attached to a ref as an inline snippet (at most 8192 bytes), matched in order
        #[arg(long = "ref-snippet-file", value_name = "PATH")]
        ref_snippet_files: Vec<String>,
    },
    /// Answer an open ask in one call: claims `ask:<N>`, posts `answer to #N: <text>`, releases the claim (#241). If
    /// another member holds the claim it says so and posts nothing. ROOM may be `dm:MEMBER` (or the dm room name) to
    /// answer a private ask (#1189). Flags go before the text: everything after the number is the message
    #[command(display_order = 4)]
    Answer {
        room: String,
        number: i64,
        /// The answer: everything after the number is text, so a leading dash or --word is part of it
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Read unread messages in a room and advance the cursor
    #[command(display_order = 5)]
    Read {
        room: String,
        /// Do not advance the cursor
        #[arg(long)]
        peek: bool,
        /// Print only how many messages are unread and leave them unread (read only, implies --peek; #1011)
        #[arg(long)]
        count: bool,
        /// One JSON object per message (the fields of `history --json`), and a last `{"more":N}` object when the cap
        /// left messages out; marks what it showed read like the text form (#3097)
        #[arg(long)]
        json: bool,
    },
    /// Look back in a room: the newest 20 messages, or `--last N`, or the next 20 after `--since SEQ`. Prints
    /// everyone's messages as `read` does and moves no read cursor.
    #[command(display_order = 6)]
    History {
        /// The room; without one, every room you have joined
        room: Option<String>,
        /// The newest N messages (at most 200); with `--since`, the newest N after it
        #[arg(long)]
        last: Option<usize>,
        /// Only messages after this seq; alone, the next 20, so a long room can be paged
        #[arg(long)]
        since: Option<i64>,
        /// One JSON object per message, with the fields of the text row, and a last `{"more":N,"resume_since":S}`
        /// object when the cap left messages out (#3097)
        #[arg(long)]
        json: bool,
        /// Only the decisions a user typed into a prompt (#3253), from the whole room
        #[arg(long, conflicts_with_all = ["json", "last", "since"])]
        decisions: bool,
    },
    /// Find earlier asks in a room's history that someone already answered and that look like the text (#239), with
    /// the answer. A match is the text as a substring of the ask, or two shared words of 4 or more letters (one
    /// when the text has one); nothing is guessed beyond that. Read only: moves no cursor and posts nothing
    #[command(display_order = 7)]
    Find {
        /// The room to search
        room: String,
        /// The text to look for, such as the question you are about to ask
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
    },
    /// Invite a member to a room: post a content-free pointer (`klatch join <room>`) in a room it is already in.
    /// It joins nobody; the invited session decides. It reaches a session through the hooks or the watcher it has.
    #[command(display_order = 9)]
    Invite {
        member: String,
        room: String,
        /// The room both of you are in, where the pointer is posted
        #[arg(long, default_value = "lobby")]
        via: String,
    },
    /// Grant a member a clearance in one room (#893), as that room's grantor (its creator, unless the person at the
    /// terminal named another). At most your own clearance, the room's label and the agent cap, never the top level,
    /// never to yourself; it raises nobody's clearance anywhere else. Audited.
    #[command(display_order = 10)]
    Grant {
        room: String,
        member: String,
        label: String,
    },
    /// Set how long a gone holder's claims linger in a room you created (#3187): SECS (30 up to the grace in force,
    /// 300 by default) or `off` for the default. Only the room's creator may; a claim cannot set its own. Audited.
    #[command(display_order = 11)]
    LeaseGrace {
        room: String,
        /// Seconds, or `off`
        secs: String,
    },
    /// Opt a room you created into facts-first briefings (#3057): a session start then lists the recent `fact:` posts
    /// and the open `decision:` asks apart from the other asks. Only the room's creator may. Audited.
    #[command(display_order = 11)]
    FactsFirst {
        room: String,
        /// `on` or `off`
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
    /// Cap the open PRs of a room you created (#3062): a `pr:` claim that would make one more than N is refused. Only
    /// live claims count. Only the room's creator may. Audited.
    #[command(display_order = 11)]
    PrCap {
        room: String,
        /// The most open PRs (1 or more), or `off`
        cap: String,
    },
    /// List members of a room with last activity
    #[command(display_order = 12)]
    Who {
        /// The room; without one, every room you have joined
        room: Option<String>,
        /// List every member, including those not seen for over 10 minutes
        #[arg(long)]
        all: bool,
        /// Mark `process: exited` on a member whose session's process is gone (reads the process table; only
        /// sessions of this machine and user; no mark means alive or unknown)
        #[arg(long)]
        probe: bool,
        /// One JSON object per member, with the fields of the text line (#3097)
        #[arg(long)]
        json: bool,
    },
    /// Show what you can learn about each recipient of your message SEQ in ROOM: parked, seen active after the post,
    /// or not seen since. Liveness only (what `who` already shows); not proof anyone was shown or read it
    #[command(display_order = 13)]
    Receipt { room: String, seq: i64 },
    /// Mute a room: your hook then shows only messages that mention you as @your-name (`read` still shows all)
    #[command(display_order = 24)]
    Mute { room: String },
    /// Unmute a room
    #[command(display_order = 25)]
    Unmute { room: String },
    /// Show or set what your hook and wake show without being asked: `all` (the default for the hook; the wake, by default, counts only mail for you: an @mention, a broadcast, a routed ask or a direct message) or `scope` (only your own
    /// scope, messages addressed to you as @your-name, and broadcasts, `post --kind broadcast` or the older @all). `read` and `history` still show all
    #[command(display_order = 26)]
    View {
        /// `all`, `scope` or `default` (clear what you chose); omit to show the current view
        view: Option<String>,
    },
    /// Set your status in a room (for example "done"), shown by who and the board. `-` reads the text from stdin. Flags go before the text: everything after the room is the status
    #[command(display_order = 29)]
    Status {
        room: String,
        /// The status: everything after the room is text, so a leading dash or --word is part of it
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        status: Vec<String>,
    },
}

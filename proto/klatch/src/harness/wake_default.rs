//! The wake default of each harness, in one place (#2324). `klatch init` installs what a row names and `klatch
//! doctor` reports the gap from the same row, so the two cannot disagree. A row says how a message reaches a session
//! that is idle: the default path, the fallback, and whether the default wakes an idle session at all.
//!
//! Not here: the per-member choice between a socket nudge and the hook and watcher (`domain/wake_path.rs`).

/// How a message reaches a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakePath {
    /// The channel server (`klatch-server channel`, registered by `init --channel`).
    Channel,
    /// The asyncRewake wake watcher (`init --wake`), retired in #3168: it stopped after 3500 s. Kept so a row can name it.
    WakeWatcher,
    /// The inbox wake (`init --wake-inbox`, Claude Code 2.1.224 or later): a plain async hook with no time limit.
    InboxWake,
    /// The synchronous hooks (the next prompt or tool call) and `klatch wait`; nothing wakes an idle session.
    SyncHooksAndWait,
    /// The command line only: `klatch wait` and `klatch read`, and an instructions file.
    CliPull,
}

/// One harness row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WakeRow {
    /// What `Harness::id` returns.
    pub harness: &'static str,
    pub default: WakePath,
    pub fallback: Option<WakePath>,
    /// Whether the default path reaches an idle session.
    pub wakes_idle: bool,
    /// What init and doctor say about this row, one sentence.
    pub note: &'static str,
}

/// Whether channels are the Claude Code default. They are in beta (#2777): the inbox wake stays the default and
/// `init --channel` stays opt in. The flip is this one constant, once the beta ends.
pub const CLAUDE_CODE_CHANNELS_DEFAULT: bool = false;

pub const CLAUDE_CODE_BETA: WakeRow = WakeRow {
    harness: "claude-code",
    default: WakePath::InboxWake,
    fallback: Some(WakePath::SyncHooksAndWait),
    wakes_idle: true,
    note: "without the inbox wake an idle session does not see new mail until its next prompt or tool call (klatch init --wake-inbox turns it on and needs Claude Code 2.1.224 or later; klatch init --channel is the beta alternative)",
};

pub const CLAUDE_CODE_CHANNELS: WakeRow = WakeRow {
    harness: "claude-code",
    default: WakePath::Channel,
    fallback: Some(WakePath::InboxWake),
    wakes_idle: true,
    note: "the channel server wakes an idle session; the inbox wake (klatch init --wake-inbox, Claude Code 2.1.224 or later) stays an opt-in second path",
};

pub const CODEX: WakeRow = WakeRow {
    harness: "codex",
    default: WakePath::SyncHooksAndWait,
    fallback: None,
    wakes_idle: false,
    note: "an idle Codex session is not woken: Codex skips async hooks and `codex queue` has no sender, so mail arrives at the next prompt or tool call or when the session runs `klatch wait`; a headless worker is the opt-in way to start work without a person",
};

pub const GENERIC: WakeRow = WakeRow {
    harness: "generic",
    default: WakePath::CliPull,
    fallback: None,
    wakes_idle: false,
    note: "nothing wakes an idle session; pull with `klatch wait` or `klatch read`",
};

/// The row for a harness id; a harness with no row of its own is generic.
pub fn wake_row(harness: &str) -> WakeRow {
    match harness {
        "claude-code" if CLAUDE_CODE_CHANNELS_DEFAULT => CLAUDE_CODE_CHANNELS,
        "claude-code" => CLAUDE_CODE_BETA,
        "codex" => CODEX,
        _ => GENERIC,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_keeps_the_inbox_wake_default_while_channels_are_in_beta() {
        const { assert!(!CLAUDE_CODE_CHANNELS_DEFAULT) };
        let row = wake_row("claude-code");
        assert_eq!(row.default, WakePath::InboxWake);
        assert!(row.note.contains("2.1.224"));
        assert!(!row.note.contains("init --wake "));
        assert_eq!(row.fallback, Some(WakePath::SyncHooksAndWait));
    }

    #[test]
    fn the_channels_row_makes_the_channel_the_default_and_keeps_the_inbox_wake() {
        assert_eq!(CLAUDE_CODE_CHANNELS.default, WakePath::Channel);
        assert_eq!(CLAUDE_CODE_CHANNELS.fallback, Some(WakePath::InboxWake));
    }

    #[test]
    fn codex_is_sync_hooks_and_wait_and_says_an_idle_session_is_not_woken() {
        let row = wake_row("codex");
        assert_eq!(row.default, WakePath::SyncHooksAndWait);
        assert_eq!(row.fallback, None);
        assert!(!row.wakes_idle);
        assert!(row.note.contains("idle Codex session is not woken"));
        assert!(row.note.contains("klatch wait"));
    }

    #[test]
    fn an_unknown_harness_is_generic() {
        for id in ["generic", "cursor", ""] {
            assert_eq!(wake_row(id), GENERIC);
        }
        assert_eq!(GENERIC.default, WakePath::CliPull);
    }

    #[test]
    fn every_row_names_its_harness_and_no_note_has_an_em_dash() {
        for (id, row) in [
            ("claude-code", CLAUDE_CODE_BETA),
            ("claude-code", CLAUDE_CODE_CHANNELS),
            ("codex", CODEX),
            ("generic", GENERIC),
        ] {
            assert_eq!(row.harness, id);
            assert!(!row.note.contains('\u{2014}'));
        }
    }
}

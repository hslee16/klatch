//! The real source of the harness shown by `who` and the board (#1561 item 2): the registry records the hooks wrote.
//!
//! The Claude Code registry (`~/.claude/sessions`) and the Codex registry (`<klatch home>/harness/codex`) are looked
//! at for a record of the member's session. The word shown is chosen by which registry holds the record, never read
//! from the record, so no text of a record (which any process of the same user can write) reaches a display. Display
//! only: a record shown here grants nothing, and the join and every capability decide as they always did, from the
//! process tree. A session found in both registries, an unreadable directory and a record another user could have
//! written (Codex) all show nothing.

use crate::gateway::HarnessRecords;
use crate::harness::{FsRegistry, OwnRegistry, Registry};
use std::path::PathBuf;

/// The word shown for a session recorded in the Claude Code registry.
pub const CLAUDE_CODE: &str = "claude-code";
/// The word shown for a session recorded in the Codex registry.
pub const CODEX: &str = "codex";

pub struct FsHarnessRecords {
    claude: FsRegistry,
    codex: OwnRegistry,
}

impl FsHarnessRecords {
    /// The registries in these two directories; the Codex one is believed only when it and its files belong to `uid`
    /// and no one else can write them (the rule the join applies to it).
    pub fn new(claude_dir: PathBuf, codex_dir: PathBuf, uid: u32) -> Self {
        Self {
            claude: FsRegistry { dir: claude_dir },
            codex: OwnRegistry {
                dir: codex_dir,
                uid,
            },
        }
    }
}

fn holds(registry: &dyn Registry, session: &str) -> bool {
    registry
        .records()
        .0
        .iter()
        .any(|record| record.session_id == session)
}

impl HarnessRecords for FsHarnessRecords {
    fn harness_of(&self, session: &str) -> Option<&'static str> {
        if session.is_empty() {
            return None;
        }
        match (holds(&self.claude, session), holds(&self.codex, session)) {
            (true, false) => Some(CLAUDE_CODE),
            (false, true) => Some(CODEX),
            // no record, or two registries that disagree: nothing is shown rather than a guess
            _ => None,
        }
    }
}

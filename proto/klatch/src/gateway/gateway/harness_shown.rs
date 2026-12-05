//! Where the harness shown for a member comes from (#1561 item 2). A source answers, for a session id, which harness
//! a registry record says that session runs in, as a fixed word. It is read only by the display overlay
//! (`with_harness_shown`); the harness shown is never an input to any rule, refusal, role, key or admin act, and the
//! source-scan test `evidence_level_is_display_only` fails if code outside the display and wire files names it.

use super::*;

/// The harness recorded for a session, as one fixed word (`claude-code`, `codex`), or `None` when no record says.
pub trait HarnessRecords {
    fn harness_of(&self, session: &str) -> Option<&'static str>;
}

impl<S: Store> Gateway<S> {
    /// Show members' harness, read from the registry records `source` finds. Without it nothing is shown.
    pub fn with_harness_records(mut self, source: impl HarnessRecords + 'static) -> Self {
        self.harness_records = Some(Box::new(source));
        self
    }
}

//! The harness a launcher declares for a local worker (#880, owner decision 2026-12-03, option a). The human who runs
//! `klatch worker issue --harness H` (or the launcher the human runs) says which harness the worker is started in, and
//! `who` and the board show it labelled `declared`.
//!
//! A declaration is not evidence. Nobody verified it in the running process; it is the launcher's word, recorded when
//! the credential is issued. It is shown and read by nothing: it grants no capability, no wake and no authority, it is
//! not the harness read from a registry record (#1561), and it is not the evidence level (#1410). A room that requires
//! a capability still refuses the worker as the generic floor. The vocabulary is closed (an enum, never free text), so
//! a forged or hostile value cannot reach a display: anything outside it parses to nothing.

/// A harness a launcher may declare. Closed on purpose: add a variant only with a design item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredHarness {
    ClaudeCode,
    Codex,
}

impl DeclaredHarness {
    /// Every word of the vocabulary, for the error that names the choices.
    pub const WORDS: &'static [&'static str] = &["claude-code", "codex"];

    /// The word shown on `who`, the board and the wire, and stored with the credential.
    pub fn word(self) -> &'static str {
        match self {
            DeclaredHarness::ClaudeCode => "claude-code",
            DeclaredHarness::Codex => "codex",
        }
    }

    /// The harness a word names; exact match only (no case folding, no trimming), so no near miss is accepted and
    /// nothing outside the vocabulary becomes a value.
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "claude-code" => Some(DeclaredHarness::ClaudeCode),
            "codex" => Some(DeclaredHarness::Codex),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_fixed_and_round_trip() {
        assert_eq!(DeclaredHarness::WORDS, ["claude-code", "codex"]);
        for w in DeclaredHarness::WORDS {
            assert_eq!(DeclaredHarness::parse(w).unwrap().word(), *w);
        }
    }

    #[test]
    fn only_an_exact_word_parses() {
        let long = "x".repeat(10_000);
        for hostile in [
            "",
            " codex",
            "codex ",
            "codex\n",
            "CODEX",
            "Claude-Code",
            "claude_code",
            "claude-code\u{0}",
            "codex\u{202e}",
            "codex\u{200b}",
            "codex;claude-code",
            "claude-code\nevidence: credentialed",
            "\u{1b}[31mcodex",
            "codex\u{ff}",
            "cod\u{435}x",
            long.as_str(),
        ] {
            assert_eq!(DeclaredHarness::parse(hostile), None, "{hostile:?}");
        }
    }
}

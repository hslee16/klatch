//! Why a wake woke a session (#2772 follow-up): the kinds of mail that counted, in a fixed set of words so the pointer
//! can say what to do without ever carrying a message, a sender or any free text. A session that is told "an answer to
//! your ask #42" knows what it is waiting on; "1 unread" told it nothing.

/// What counted among the unread messages that woke a member, by kind. Counts and ask numbers only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WakeWhy {
    /// Messages that mention the member as `@name`.
    pub mentions: usize,
    /// Broadcasts (`@all`, or the kind `broadcast`).
    pub broadcasts: usize,
    /// Asks routed to the member, by ask number.
    pub routed: Vec<i64>,
    /// A helper's word (answer, decline, failure, partial, question) on an ask the member posted, by ask number.
    pub on_own_ask: Vec<i64>,
    /// Who sent the unread messages that counted, each once in the order first seen. Only names that pass
    /// `valid_name` are kept, so a hostile name cannot carry a sentence into the pointer.
    pub from: Vec<String>,
}

impl WakeWhy {
    /// Nothing classed: the wake came from a view the member chose (`all` or `scope`), not from mail for it.
    pub fn is_empty(&self) -> bool {
        self.mentions == 0
            && self.broadcasts == 0
            && self.routed.is_empty()
            && self.on_own_ask.is_empty()
    }

    /// The senders for the pointer: `bob`, `bob, carol` or `bob, carol, dave and 2 more`. Empty when none is known.
    pub fn from_phrase(&self) -> String {
        let shown: Vec<&str> = self.from.iter().take(3).map(String::as_str).collect();
        let more = self.from.len().saturating_sub(3);
        match (shown.len(), more) {
            (0, _) => String::new(),
            (_, 0) => shown.join(", "),
            (_, n) => format!("{} and {n} more", shown.join(", ")),
        }
    }

    /// The phrase for the pointer, for example `a reply on your ask #42, 2 mentions`. Empty when nothing classed.
    /// Ask numbers are listed up to three; the rest are counted.
    pub fn phrase(&self) -> String {
        let mut parts = Vec::new();
        if !self.on_own_ask.is_empty() {
            parts.push(numbered(
                "a reply on your ask",
                "replies on your asks",
                &self.on_own_ask,
            ));
        }
        if !self.routed.is_empty() {
            parts.push(numbered(
                "an ask routed to you",
                "asks routed to you",
                &self.routed,
            ));
        }
        if self.mentions > 0 {
            parts.push(counted(self.mentions, "mention of you", "mentions of you"));
        }
        if self.broadcasts > 0 {
            parts.push(counted(self.broadcasts, "broadcast", "broadcasts"));
        }
        parts.join(", ")
    }
}

fn counted(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn numbered(one: &str, many: &str, seqs: &[i64]) -> String {
    let mut sorted = seqs.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let shown: Vec<String> = sorted.iter().take(3).map(|n| format!("#{n}")).collect();
    let more = sorted.len().saturating_sub(3);
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    if sorted.len() == 1 {
        format!("{one} {}", shown[0])
    } else {
        format!("{many} {}{tail}", shown.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_senders_are_listed_up_to_three_and_the_rest_counted() {
        let from = |names: &[&str]| WakeWhy {
            from: names.iter().map(|n| n.to_string()).collect(),
            ..WakeWhy::default()
        };
        assert_eq!(from(&[]).from_phrase(), "");
        assert_eq!(from(&["bob"]).from_phrase(), "bob");
        assert_eq!(from(&["bob", "carol"]).from_phrase(), "bob, carol");
        assert_eq!(
            from(&["a", "b", "c", "d", "e"]).from_phrase(),
            "a, b, c and 2 more"
        );
    }

    #[test]
    fn nothing_classed_says_nothing() {
        assert!(WakeWhy::default().is_empty());
        assert_eq!(WakeWhy::default().phrase(), "");
    }

    #[test]
    fn a_reply_on_one_own_ask_names_the_ask() {
        let w = WakeWhy {
            on_own_ask: vec![42],
            ..WakeWhy::default()
        };
        assert_eq!(w.phrase(), "a reply on your ask #42");
    }

    #[test]
    fn several_kinds_are_listed_in_the_order_of_what_the_session_waits_on() {
        let w = WakeWhy {
            mentions: 2,
            broadcasts: 1,
            routed: vec![7],
            on_own_ask: vec![42, 9, 42],
            ..WakeWhy::default()
        };
        assert_eq!(
            w.phrase(),
            "replies on your asks #9, #42, an ask routed to you #7, 2 mentions of you, 1 broadcast"
        );
    }

    #[test]
    fn more_than_three_asks_are_counted_not_listed() {
        let w = WakeWhy {
            on_own_ask: vec![1, 2, 3, 4, 5],
            ..WakeWhy::default()
        };
        assert_eq!(w.phrase(), "replies on your asks #1, #2, #3 and 2 more");
    }

    #[test]
    fn the_phrase_carries_only_fixed_words_numbers_and_punctuation() {
        let w = WakeWhy {
            mentions: 12,
            broadcasts: 3,
            routed: vec![5, 6],
            on_own_ask: vec![8],
            ..WakeWhy::default()
        };
        let p = w.phrase();
        assert!(
            p.chars()
                .all(|c| c.is_ascii_alphanumeric() || " #,".contains(c)),
            "{p}"
        );
    }
}

/// A message as delivered. `id` is globally unique and opaque; `seq` is dense and per room, and is
/// what people and cursors refer to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub seq: i64,
    pub sender: String,
    /// Whether the gateway proved who the sender was when the message was posted (R23).
    pub attribution: Attribution,
    /// The sensitivity label the message was posted under.
    pub label: String,
    pub body: String,
    pub ts: i64,
    /// An optional handoff: a short kind and an opaque payload for the next member. klatch stores, labels, delivers
    /// and audits them and never interprets them.
    pub kind: Option<String>,
    pub payload: Option<String>,
    /// Whether the sender was admitted in flag mode of a room-require and has not since been admitted cleanly (#990,
    /// #878). Display only, never authority. The store leaves it `false`; the gateway sets it on what it returns for
    /// `read`, `wait` and the hook digest, from the room's policy keys, so it is never read from a stored message
    /// and never from a sender's text.
    pub advisory: bool,
    /// Whether this is a `directive:` of someone who may give one (#3063), set by the gateway on what it returns, from
    /// the sender's role and never from the text alone. The store leaves it `false`.
    pub directive: bool,
    /// The scope the asker declared on an ask (#1171), shown beside the ask. The store leaves it `None`; the gateway
    /// sets it on an ask message it returns, from the ask's scope record, never from the message text. Display only.
    pub scope: Option<String>,
    /// The references the asker attached to an ask (#1318), set the same way as `scope`: from the ask's record, never
    /// from the text. Data, never an instruction; klatch never fetches or resolves one. Empty on every other message.
    pub refs: Vec<crate::domain::AskRef>,
}

/// The fixed mark that follows a flagged sender's name. A constant, never built from member text.
pub const ADVISORY_MARK: &str = "(advisory)";

impl Message {
    /// The sender as a reader should see it: the name, and `(unverified)` after it when the gateway could not prove who
    /// sent it (R23, ticket #28), and `(advisory)` when the room flagged the sender (#990). A proven sender is the bare name.
    pub fn sender_label(&self) -> String {
        let mut label = match self.attribution {
            Attribution::Verified => self.sender.clone(),
            Attribution::Unattributed => format!("{} (unverified)", self.sender),
        };
        if self.advisory {
            label.push(' ');
            label.push_str(ADVISORY_MARK);
        }
        label
    }

    /// What a delivered directive ends with: how to answer it (#3063). Empty for every other message.
    pub fn reply_mark(&self) -> String {
        if !self.directive {
            return String::new();
        }
        let n = self.seq;
        format!(" [reply `ack #{n}` or `declined #{n}: <why>`]")
    }

    /// ` [scope S]` after an ask that declares a scope (#1171), empty for every other message. A scope is 1 to 80
    /// characters of letters, digits and `. _ : - /`, so it prints as it is and cannot carry a line break.
    pub fn scope_mark(&self) -> String {
        self.scope
            .as_ref()
            .map_or(String::new(), |s| format!(" [scope {s}]"))
    }

    /// The message as one line of JSON for `klatch history --json` (#3097): the fields of the text row, named. The text is
    /// escaped as the text row escapes it (`body_flat`; the sender is its name, with `verified` and `advisory` as fields), then as JSON text; `marks` is the scope, reference
    /// and handoff notes the row ends with, or null.
    pub fn json_row(&self) -> String {
        use super::hook::Escaped;
        let text = |s: &str| format!("{}", Escaped(s));
        let marks = format!(
            "{}{}{}{}",
            self.reply_mark(),
            self.scope_mark(),
            self.refs_mark(),
            self.handoff_mark()
        );
        let marks = marks.trim();
        format!(
            "{{\"seq\":{},\"ts\":{},\"sender\":\"{}\",\"verified\":{},\"advisory\":{},\"text\":\"{}\",\"marks\":{}}}",
            self.seq,
            self.ts,
            text(&crate::domain::flat(&self.sender)),
            matches!(self.attribution, Attribution::Verified),
            self.advisory,
            text(&crate::domain::body_flat(&self.body)),
            if marks.is_empty() {
                "null".to_string()
            } else {
                format!("\"{}\"", text(marks))
            }
        )
    }

    /// ` [refs pr o/r#12, ticket #4 +2]` after an ask that carries refs (#1318): the first few, inert and on one line.
    /// Empty for every other message.
    pub fn refs_mark(&self) -> String {
        crate::domain::refs_mark(&self.refs)
    }

    /// A handoff as `read`, `wait` and `history` print it: the kind and the payload on the same line, folded and cut,
    /// marked as data like everything else in the line. Empty for a message without a kind.
    pub fn handoff_mark(&self) -> String {
        use crate::domain::{body_flat, flat};
        let Some(kind) = &self.kind else {
            return String::new();
        };
        // the words are already the message's text (#3253)
        if kind == crate::domain::USER_DECISION_KIND {
            return " [from a user prompt]".to_string();
        }
        match &self.payload {
            Some(p) => {
                let flat_p = body_flat(p);
                let shown: String = flat_p.chars().take(240).collect();
                let more = if flat_p.chars().count() > 240 {
                    // not `...`: a payload may end in dots; backslashes are kept here, so `[cut]` is the mark (#1917)
                    "[cut]"
                } else {
                    ""
                };
                format!(" [handoff {} payload={shown}{more}]", flat(kind))
            }
            None => format!(" [handoff {}]", flat(kind)),
        }
    }
}

/// What a successful post returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posted {
    pub id: String,
    pub seq: i64,
}

/// The last-seen of a seat nothing was ever run from (#2326).
pub const NEVER_SEEN: i64 = 0;

/// `last seen 5s ago`, or that the member never was.
pub fn last_seen_phrase(last_seen: i64, now: i64) -> String {
    match last_seen {
        NEVER_SEEN => "never seen in this room".to_string(),
        then => format!("last seen {}s ago", crate::domain::secs_between(now, then)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberInfo {
    pub name: String,
    /// When the member joined the room; 0 when unknown.
    pub joined: i64,
    /// When the member last ran something in the room; [`NEVER_SEEN`] when it never has.
    pub last_seen: i64,
    /// The status the member set with the `status` operation (for example `done`), if any.
    pub status: Option<String>,
    /// When the status was set (seconds); 0 when unknown (a status set before schema 32). Shows its age (#260).
    pub status_ts: i64,
    /// The member whose session started this one (a headless worker started from an interactive session), if known.
    pub parent: Option<String>,
    /// A declared long wait (a `parked:` post or the Stop hook). It holds only while its return time is ahead
    /// (`Parked::holds`); an expired one is still returned so a reader can say the return time has passed.
    pub parked: Option<crate::domain::Parked>,
    /// What sort of member this is (item 103), for display only. The store leaves it `None`; the gateway fills it from
    /// the session record (a session) or the member's own declaration.
    pub kind: Option<crate::domain::MemberKind>,
    /// Where klatch observed the member (#181), for display and grouping only: the repository id and the short
    /// name of the directory, never the path. The store leaves it `None`; the gateway fills it. Never authority.
    pub place: Option<MemberPlace>,
    /// The permission mode the member last reported from a hook (#553), for display and for choosing a wake path
    /// (#677). Self-reported and as new as its last hook, so never authority. The store leaves it `None`; the gateway
    /// fills it. `None` means no hook has reported.
    pub mode: Option<String>,
    /// Whether the member was admitted in flag mode of a room-require (#61, #878): its harness lacks a capability the
    /// room asked for, so its reliability is advisory. For display only, never authority. The store leaves it
    /// `false`; the gateway fills it.
    pub advisory: bool,
    /// How much identity evidence klatch holds for the member (#1410), for display only: never read by a rule, a
    /// refusal, a warning or an admin act. The store leaves it `Unverified`; the gateway fills it.
    pub evidence: crate::domain::EvidenceLevel,
    /// The harness the member's session runs in (`claude-code`, `codex`), read at display time from the registry
    /// record of its session (#1561 item 2): never stored, `None` when there is no record. A fixed word, for display
    /// only; never read by a rule, a refusal, a role, a key or an admin act. The store leaves it `None`; the
    /// gateway fills it.
    pub harness_shown: Option<String>,
    /// The harness the launcher declared for a local worker when it issued the credential (#880), a word of the closed
    /// closed vocabulary, shown labelled `declared`. The launcher's word, not evidence: nobody verified it
    /// in the running process. `None` for a member with no live credential or none declared. Display only; never
    /// read by a rule, a refusal, a role, a key or an admin act. The store leaves it `None`; the gateway fills it.
    pub declared_harness: Option<String>,
    /// The seat the member name is (#2771): its kind and holder, for display only. `None` for an ephemeral name (no seat).
    pub seat: Option<crate::domain::SeatShown>,
}

/// What a reader of `who` or the board may learn of where a member works: the derived repository id and the last
/// component of its starting directory. The full path is never shown (it can carry a user name or a client name,
/// and a member that cannot see the member's files has no need of it). These are observations made by the host; a
/// directory can name another repository's git directory, so a value can be made to match, and nothing may grant
/// access because two members share one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberPlace {
    pub repository: Option<String>,
    pub directory: Option<String>,
    /// The member's declared scope names a repository (`git:...`) other than the derived one (#894). The declared
    /// scope still wins; this only makes the difference visible, as one fixed word. Never a path or a name.
    pub scope_differs: bool,
}

/// One member waiting on one live claim: a refused claim attempt still inside the wait window, joined to the claim
/// that blocks it (#1725). Names, paths and seconds only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimWait {
    /// The member that was refused.
    pub member: String,
    /// The path it asked for.
    pub path: String,
    /// The member that holds the blocking claim.
    pub holder: String,
    /// The path of the blocking claim (it may be wider than `path`).
    pub claim: String,
    /// Seconds since the member's latest refused attempt.
    pub waiting_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub path: String,
    pub owner: String,
    pub reason: String,
    /// Unix seconds at which the claim lapses.
    pub expires: i64,
    /// The scope the claim lives in: empty for a member with none, `*` for a shared or room-wide claim, otherwise
    /// the claimer's scope (DESIGN section 27).
    pub scope: String,
    /// Unix seconds at which the holder first took the claim (a renewal keeps it); 0 when the store does not know.
    pub since: i64,
}

impl Claim {
    /// Seconds the holder has held the claim, or `None` when the start is unknown.
    pub fn held(&self, now: i64) -> Option<i64> {
        (self.since > 0).then(|| crate::domain::secs_between(now, self.since))
    }

    /// One `klatch claims` row, every typed field escaped.
    pub fn row(&self, now: i64) -> String {
        let scope = if self.scope.is_empty() {
            String::new()
        } else {
            format!("\tscope: {}", crate::domain::safe_line(&self.scope))
        };
        let held = self
            .held(now)
            .map(|n| format!("\theld: {n}s"))
            .unwrap_or_default();
        format!(
            "{}\t{}\t{}s left\t{}{scope}{held}",
            crate::domain::safe_line(&self.path),
            crate::domain::safe_line(&self.owner),
            crate::domain::secs_between(self.expires, now),
            crate::domain::safe_line(&self.reason)
        )
    }
}

impl Claim {
    /// The same claim as one line of JSON for `klatch claims --json` (#3097): the fields of the text row, named. Typed text
    /// is escaped as in the row first (`safe_line`), then as JSON text.
    pub fn json_row(&self, now: i64) -> String {
        use super::hook::Escaped;
        let text = |s: &str| format!("{}", Escaped(&crate::domain::safe_line(s)));
        format!(
            "{{\"path\":\"{}\",\"owner\":\"{}\",\"reason\":\"{}\",\"expires\":{},\"seconds_left\":{},\"scope\":\"{}\",\"held_seconds\":{}}}",
            text(&self.path),
            text(&self.owner),
            text(&self.reason),
            self.expires,
            crate::domain::secs_between(self.expires, now),
            text(&self.scope),
            self.held(now).map_or("null".to_string(), |n| n.to_string())
        )
    }
}

/// A claim a member was shown earlier that is no longer held (released, or lapsed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasedClaim {
    pub owner: String,
    pub path: String,
    /// What the holder said it changed when it released (#272), if anything.
    pub note: Option<String>,
}

/// One administrative act (`klatch admin ...`), kept so the human can see what was done and when (R11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    pub ts: i64,
    pub action: String,
    pub target: String,
    pub detail: String,
}

/// One refused call, kept so the refusal can be seen and counted (R27). It holds the rule that refused and never the
/// text that triggered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusalRecord {
    pub ts: i64,
    pub member: String,
    pub room: String,
    pub operation: String,
    pub rule: String,
}

/// What became of one crossing the caller asked for (#516): a state and a fixed-form reason. Never the message text,
/// the reviewer's own reason, a redaction or the name of a private term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossingStatus {
    pub id: i64,
    pub room: String,
    pub seq: i64,
    pub to_room: String,
    /// `waiting`, `approved`, `denied`, `released` or `blocked`.
    pub state: String,
    /// One fixed sentence per state and category; empty while waiting.
    pub why: String,
}

/// The latest release of a path that carried a note: who released it, what they said, when, and whether that release
/// itself was proven to be the owner's (#2436).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNote {
    pub owner: String,
    pub note: String,
    pub ts: i64,
    /// How the releaser was attributed at the release. A record written before this was kept reads as unattributed.
    pub attribution: Attribution,
}

/// What changed in other members' claims since a member was last shown them: claims it has not seen (or
/// that were renewed with a new expiry) and claims it saw that are gone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaimChanges {
    pub added: Vec<Claim>,
    pub released: Vec<ReleasedClaim>,
}

/// Whether the gateway could prove who is calling. An unattributed caller must be shown as such (R23).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attribution {
    Verified,
    Unattributed,
}

/// The caller of a gateway operation. Produced at the transport edge from evidence about the peer; the
/// gateway never trusts a name carried inside a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    pub member: String,
    pub attribution: Attribution,
    /// The token this principal proved, when a credential is how it was verified (#2344).
    proved: Option<ProvedToken>,
}

/// The hash of a token a principal proved. It is never printed.
#[derive(Clone, PartialEq, Eq)]
struct ProvedToken(Vec<u8>);

impl std::fmt::Debug for ProvedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

impl Principal {
    pub fn verified(member: &str) -> Self {
        Self {
            member: member.into(),
            attribution: Attribution::Verified,
            proved: None,
        }
    }

    pub fn unattributed(member: &str) -> Self {
        Self {
            member: member.into(),
            attribution: Attribution::Unattributed,
            proved: None,
        }
    }

    /// Bind the principal to the token it proved, by that token's hash: it then acts only while that token is the
    /// member's credential, not merely while the member has one (#2344).
    #[must_use]
    pub fn bound_to(mut self, token_hash: &[u8]) -> Self {
        self.proved = Some(ProvedToken(token_hash.to_vec()));
        self
    }

    /// Carry over what `checked` proved, for an edge that builds its principal from evidence after the token check.
    #[must_use]
    pub fn with_proof_of(mut self, checked: &Principal) -> Self {
        self.proved = checked.proved.clone();
        self
    }

    /// Whether this principal proved a token that is not the one behind `current_hash`. False for a principal that
    /// proved no token.
    pub fn proved_other_than(&self, current_hash: &[u8]) -> bool {
        self.proved.as_ref().is_some_and(|p| p.0 != current_hash)
    }

    /// Whether this principal was verified by a token.
    pub fn proved_a_token(&self) -> bool {
        self.proved.is_some()
    }
}

/// The latest run of one hook event for a member: when, how many times so far, and how much it printed.
/// Never the content, only its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookRun {
    pub event: String,
    pub last_ts: i64,
    pub runs: i64,
    pub last_bytes: i64,
    /// Bytes this event has put into the member's context in all its runs, and the most one run did (#1406). Sizes only.
    pub total_bytes: i64,
    pub max_bytes: i64,
    /// Bytes this event has injected since the member's latest `SessionStart`: the part of the session budget it spent.
    pub since_start: i64,
    /// Seconds that ended with a run of this event, inside a turn and between turns (#3071). Durations only.
    pub in_turn_secs: i64,
    pub between_secs: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn principals_carry_their_attribution() {
        assert_eq!(Principal::verified("a").attribution, Attribution::Verified);
        assert_eq!(
            Principal::unattributed("a").attribution,
            Attribution::Unattributed
        );
        assert_eq!(Principal::verified("a").member, "a");
    }
}

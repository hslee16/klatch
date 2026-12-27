//! Issued credentials for workers (#121, #120, #161). A launcher asks for a credential for a member; the gateway
//! makes a token, keeps only its hash, sets the member's clearance and parent, and audits the issue. The token proves
//! the member to whoever holds it until it expires or is revoked, and a principal made from it is `Verified`, so a
//! message it posts is marked verified. That is all it is: a bearer credential with an expiry, not isolation from a
//! hostile process of the same user (DESIGN section 32 item 13).
//!
//! A failed verification is recorded under the rule `credential`, which is deliberately not one of the safety rules
//! the circuit breaker counts: anyone can send a wrong token under a worker's name, and that must not be able to
//! stop the worker.

use super::*;
use crate::domain::DeclaredHarness;
use crate::domain::bundle_form::BundleForm;
use crate::keys::Token;
use crate::store::NewCredential;

/// The longest a credential may live: a worker is short-lived, and a long-lived one should be reissued.
pub const MAX_CREDENTIAL_TTL_SECS: i64 = 30 * 24 * 3600;

/// How long a credential lives from issue at most, when the launcher asks for no other cap (#161): renewal on use
/// never passes it.
pub const DEFAULT_CREDENTIAL_MAX_LIFE_SECS: i64 = 24 * 3600;

/// What a launcher asks for.
pub struct CredentialSpec<'a> {
    pub member: &'a str,
    /// The highest label the worker may read and post, at most the agent cap.
    pub clearance: &'a str,
    /// The idle timeout in seconds: the credential lives this long from issue and, while it is used, from each use.
    pub ttl: i64,
    /// The hard cap in seconds from issue that renewal never passes; `None` is the default (24 hours), at most 30 days.
    pub max_life: Option<i64>,
    /// The member that launched the worker, shown in the audit.
    pub parent: Option<&'a str>,
}

/// A credential as an administrator sees it: no hash, and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialInfo {
    pub member: String,
    pub clearance: String,
    pub parent: String,
    pub issued: i64,
    pub expires: i64,
    /// The moment renewal never passes (0: a credential from before renewal, which is never renewed).
    pub cap: i64,
    /// When the credential was last renewed on use, from the audit; `None` if it never was.
    pub last_renewed: Option<i64>,
    /// `live`, `expired` or `revoked`.
    pub state: &'static str,
}

fn refused(reason: &str) -> Error {
    Error::Refused {
        rule: "credential".into(),
        reason: reason.into(),
    }
}

/// Prove a member from its token, at time `now`. The token is checked first, so a caller without it learns nothing
/// about whether the member has a credential or what state it is in. A free function over the store because the CLI
/// has to know who it is before it can build a gateway.
pub fn check_credential<S: Store>(
    store: &S,
    now: i64,
    member: &str,
    token: &Token,
) -> Result<Principal> {
    if !valid_name(member) {
        return Err(refused("the credential is not valid"));
    }
    let rec = store
        .credential(member)?
        .filter(|r| token.matches(&r.token_hash))
        .ok_or_else(|| refused("the credential is not valid"))?;
    if rec.revoked {
        return Err(refused("the credential was revoked"));
    }
    if now >= rec.expires {
        return Err(refused("the credential expired"));
    }
    Ok(Principal::verified(member).bound_to(&rec.token_hash))
}

/// The credential refusal rows one minute keeps (#2858, R9).
pub(super) const CREDENTIAL_REFUSAL_ROWS_PER_MINUTE: u32 = 10;

/// What the current minute has done with credential refusals: rows kept and refusals left out.
#[derive(Clone, Copy, Default)]
pub(super) struct RefusalWindow {
    minute: i64,
    kept: u32,
    left_out: u32,
}

/// The shape checks on what a launcher asks for: a usable name, a lifetime in range, a sensible parent.
fn check_spec(spec: &CredentialSpec) -> Result<()> {
    let CredentialSpec {
        member,
        ttl,
        parent,
        max_life,
        ..
    } = *spec;
    if !valid_name(member) || crate::domain::is_reserved_name(member) {
        return Err(Error::Invalid(format!(
            "not a usable worker name: {}",
            shown(member)
        )));
    }
    check_lifetimes(ttl, max_life)?;
    match parent {
        Some(p) if !valid_name(p) || p == member => Err(Error::Invalid("bad parent member".into())),
        _ => Ok(()),
    }
}

/// The lifetime of a credential and its cap, when given, are each from 1 second to `MAX_CREDENTIAL_TTL_SECS`.
fn check_lifetimes(ttl: i64, max_life: Option<i64>) -> Result<()> {
    if !(1..=MAX_CREDENTIAL_TTL_SECS).contains(&ttl) {
        return Err(Error::Invalid(format!(
            "a credential lives from 1 second to {MAX_CREDENTIAL_TTL_SECS} seconds"
        )));
    }
    if let Some(m) = max_life
        && !(1..=MAX_CREDENTIAL_TTL_SECS).contains(&m)
    {
        return Err(Error::Invalid(format!(
            "a credential's cap is from 1 second to {MAX_CREDENTIAL_TTL_SECS} seconds"
        )));
    }
    Ok(())
}

/// The policy key that holds the harness a launcher declared for a worker's credential (#880). Written only by the
/// issue below, in the same step as the credential and its clearance; read only by the display overlay
/// (in `kind.rs`), which believes it only for a live credential and only as a word of the closed `DeclaredHarness`
/// vocabulary. This file never reads it back. The declared harness is never an authorization input.
pub(super) const DECLARED_HARNESS_PREFIX: &str = "declared-harness:";

/// The audit detail of an issue: clearance, parent (or `none`), lifetime and, when declared, the harness word.
fn issue_detail(spec: &CredentialSpec, declared: Option<DeclaredHarness>) -> String {
    let parent = spec.parent.filter(|p| !p.is_empty()).unwrap_or("none");
    let declared = declared
        .map(|h| format!(" declared-harness={}", h.word()))
        .unwrap_or_default();
    format!(
        "clearance={} parent={parent} ttl={}s max-life={}s{declared}",
        spec.clearance,
        spec.ttl,
        spec.max_life.unwrap_or(DEFAULT_CREDENTIAL_MAX_LIFE_SECS)
    )
}

impl<S: Store> Gateway<S> {
    /// Issue a credential for a worker and return its token (the only time it exists outside the worker). The
    /// worker's clearance is set to the one it carries, so every check that follows applies it.
    pub fn admin_issue_credential(&self, who: &Principal, spec: &CredentialSpec) -> Result<Token> {
        self.admin_issue_credential_declaring(who, spec, None)
    }

    /// Issue a credential that also records the harness the launcher declares it starts the worker in (#880, local
    /// workers only). The declaration is the launcher's word: shown by `who` and the board labelled `declared`, and
    /// it grants nothing (no capability, no wake, no authority). A reissue replaces it, and one with `None` clears
    /// the earlier word, so a declaration never outlives the credential it was issued with.
    pub fn admin_issue_credential_declaring(
        &self,
        who: &Principal,
        spec: &CredentialSpec,
        declared: Option<DeclaredHarness>,
    ) -> Result<Token> {
        self.issue_recording(who, spec, (declared, None))
    }

    /// `admin_issue_credential_declaring` for a launcher that writes the key bundle too: the audit row of the issue also
    /// records the bundle's form (#2853), so `klatch doctor` can tell keyed credentials from keyless ones. It is the
    /// launcher's record and grants nothing.
    pub fn admin_issue_credential_for_bundle(
        &self,
        who: &Principal,
        spec: &CredentialSpec,
        declared: Option<DeclaredHarness>,
        form: BundleForm,
    ) -> Result<Token> {
        self.issue_recording(who, spec, (declared, Some(form)))
    }

    fn issue_recording(
        &self,
        who: &Principal,
        spec: &CredentialSpec,
        (declared, form): (Option<DeclaredHarness>, Option<BundleForm>),
    ) -> Result<Token> {
        check_spec(spec)?;
        let CredentialSpec {
            member,
            clearance,
            ttl,
            max_life,
            parent,
        } = *spec;
        self.check_grantable(clearance)?;
        let token =
            Token::generate().map_err(|e| Error::Backend(format!("no random source: {e}")))?;
        let parent_text = parent.unwrap_or("");
        self.administer(who, ("issue-credential", member), |now| {
            self.store.issue_credential(
                &NewCredential {
                    member,
                    token_hash: &token.hash(),
                    clearance,
                    parent: parent_text,
                    ttl,
                    max_life: max_life.unwrap_or(DEFAULT_CREDENTIAL_MAX_LIFE_SECS),
                },
                now,
            )?;
            self.store
                .policy_set(&format!("clearance:{member}"), Some(clearance), now)?;
            self.store.policy_set(
                &format!("{DECLARED_HARNESS_PREFIX}{member}"),
                declared.map(DeclaredHarness::word),
                now,
            )?;
            if parent.is_some() {
                self.store.note_parent(member, parent_text, now)?;
            }
            let form = form.map(|f| format!(" {}", f.word())).unwrap_or_default();
            Ok(issue_detail(spec, declared) + &form)
        })?;
        Ok(token)
    }

    /// Prove a member from its token (see `check_credential`), recording a failure in the refusal record.
    pub fn verify_credential(&self, member: &str, token: &Token) -> Result<Principal> {
        check_credential(&self.store, self.now(), member, token).inspect_err(|e| {
            if self.credential_refusal_may_write() {
                self.note_refusal(&Principal::unattributed(member), ("", "credential"), e);
            }
        })
    }

    /// Whether a failed credential check may write its refusal row now (#2858, R9). Every failed check used to cost a
    /// store write, so a flood of bad credentials was a flood of write-lock traffic. A minute keeps at most
    /// `CREDENTIAL_REFUSAL_ROWS_PER_MINUTE` rows, whoever sent them (the check sees a claimed name, not a source, so a
    /// cap per name would not hold against names that change). The rest are counted in memory, and when the minute is
    /// over one audit row says how many were left out. The refusal itself is never affected.
    pub(super) fn credential_refusal_may_write(&self) -> bool {
        let now = self.now();
        let minute = now - now.rem_euclid(60);
        let mut w = self.credential_refusals.get();
        if w.minute != minute {
            if w.left_out > 0 {
                let detail = format!("{} credential refusals not recorded", w.left_out);
                let row = crate::store::NewAudit::new("credential-refusals-throttled", "", &detail);
                // the minute's count is shown at the time it ended; a row that cannot be written is not retried
                let _ = self.store.record_audit(&row, w.minute + 59);
            }
            w = RefusalWindow {
                minute,
                ..RefusalWindow::default()
            };
        }
        let keep = w.kept < CREDENTIAL_REFUSAL_ROWS_PER_MINUTE;
        if keep {
            w.kept += 1;
        } else {
            w.left_out += 1;
        }
        self.credential_refusals.set(w);
        keep
    }

    /// A worker's session ended: revoke its own credential. Only a verified principal can, and only its own, so a
    /// typed name cannot end somebody else's, and a session whose credential was replaced cannot end the new one
    /// (#2344). Returns whether a credential was revoked.
    pub fn end_credential(&self, who: &Principal) -> Result<bool> {
        check_member(who)?;
        if who.attribution != crate::domain::Attribution::Verified
            || self.credential_replaced(who)?
        {
            return Ok(false);
        }
        let now = self.now();
        if !self.store.revoke_credential(&who.member, now)? {
            return Ok(false);
        }
        self.store.record_audit(
            &crate::store::NewAudit::new("end-credential", &who.member, "session ended"),
            now,
        )?;
        Ok(true)
    }

    /// Revoke a worker's credential: its token stops working at once.
    pub fn admin_revoke_credential(&self, who: &Principal, member: &str) -> Result<()> {
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        self.administer(who, ("revoke-credential", member), |now| {
            let worker = self.store.revoke_credential(member, now)?;
            let stats = self.store.revoke_stats_credential(member)?;
            if worker || stats {
                Ok(if stats { "stats".into() } else { String::new() })
            } else {
                Err(Error::NotFound(format!(
                    "{member} has no live credential",
                    member = shown(member)
                )))
            }
        })
    }

    /// Every credential and where it stands.
    pub fn admin_credentials(&self, who: &Principal) -> Result<Vec<CredentialInfo>> {
        check_member(who)?;
        self.check_guard(who, &Operation::admin("credentials", ""))?;
        let now = self.now();
        self.store
            .credentials()?
            .into_iter()
            .map(|c| {
                // an entry from before this credential was issued is an earlier one's
                let last_renewed =
                    self.store
                        .last_audit_ts("renew-credential", &c.member, c.issued)?;
                Ok(CredentialInfo {
                    last_renewed,
                    cap: c.cap,
                    state: if c.revoked {
                        "revoked"
                    } else if now >= c.expires {
                        "expired"
                    } else {
                        "live"
                    },
                    member: c.member,
                    clearance: c.clearance,
                    parent: c.parent,
                    issued: c.issued,
                    expires: c.expires,
                })
            })
            .collect()
    }
}

//! The review, credential and policy parts of the spy store.

use super::*;

impl ReviewStore for SpyStore {
    fn enqueue_review(&self, item: &crate::store::NewReview, now: i64) -> Result<i64> {
        self.inner.enqueue_review(item, now)
    }

    fn enqueue_review_capped(
        &self,
        item: &crate::store::NewReview,
        now: i64,
        cap: usize,
        total: usize,
    ) -> Result<Option<i64>> {
        self.inner.enqueue_review_capped(item, now, cap, total)
    }

    fn pending_reviews_after(
        &self,
        after: i64,
        limit: usize,
    ) -> Result<Vec<crate::store::QueuedReview>> {
        self.inner.pending_reviews_after(after, limit)
    }

    fn waiting_crossings_of(&self, requester: &str) -> Result<usize> {
        self.inner.waiting_crossings_of(requester)
    }

    fn pending_reviews(&self, limit: usize) -> Result<Vec<crate::store::QueuedReview>> {
        self.inner.pending_reviews(limit)
    }

    fn set_review_flag(&self, id: i64, note: &str) -> Result<()> {
        self.inner.set_review_flag(id, note)
    }

    fn reviews(&self, limit: usize) -> Result<Vec<crate::store::QueuedReview>> {
        self.inner.reviews(limit)
    }

    fn unapplied_reviews(&self, limit: usize) -> Result<Vec<crate::store::QueuedReview>> {
        self.inner.unapplied_reviews(limit)
    }

    fn mark_review_applied(&self, id: i64, outcome: &str) -> Result<()> {
        if self.fail_mark_applied.get() {
            return Err(Error::Backend("store down".into()));
        }
        self.inner.mark_review_applied(id, outcome)
    }

    fn crossing_notices(
        &self,
        room: &str,
        member: &str,
    ) -> Result<Vec<crate::store::QueuedReview>> {
        self.inner.crossing_notices(room, member)
    }

    fn resolve_review(&self, resolution: &ReviewResolution, now: i64) -> Result<bool> {
        self.inner.resolve_review(resolution, now)
    }
}

impl CredentialStore for SpyStore {
    fn issue_credential(&self, c: &crate::store::NewCredential, now: i64) -> Result<()> {
        self.inner.issue_credential(c, now)
    }

    fn credential(&self, member: &str) -> Result<Option<crate::store::CredentialRecord>> {
        self.inner.credential(member)
    }

    fn revoke_credential(&self, member: &str, now: i64) -> Result<bool> {
        self.inner.revoke_credential(member, now)
    }

    fn renew_credential(&self, member: &str, now: i64, step: i64) -> Result<Option<i64>> {
        self.inner.renew_credential(member, now, step)
    }

    fn credentials(&self) -> Result<Vec<crate::store::CredentialRecord>> {
        self.inner.credentials()
    }

    fn issue_stats_credential(&self, c: &crate::store::NewStatsCredential, now: i64) -> Result<()> {
        self.inner.issue_stats_credential(c, now)
    }

    fn stats_credential(
        &self,
        member: &str,
    ) -> Result<Option<crate::store::StatsCredentialRecord>> {
        self.inner.stats_credential(member)
    }

    fn stats_credentials(&self) -> Result<Vec<crate::store::StatsCredentialRecord>> {
        self.inner.stats_credentials()
    }

    fn revoke_stats_credential(&self, member: &str) -> Result<bool> {
        self.inner.revoke_stats_credential(member)
    }

    fn note_stats_read(&self, member: &str, now: i64) -> Result<()> {
        self.inner.note_stats_read(member, now)
    }
}

impl PolicyStore for SpyStore {
    fn policy_get(&self, key: &str) -> Result<Option<String>> {
        self.policy_reads.borrow_mut().push(key.to_string());
        self.inner.policy_get(key)
    }

    fn policy_set(&self, key: &str, value: Option<&str>, now: i64) -> Result<()> {
        if let Some(hook) = self.before_policy_set.borrow().as_ref() {
            hook(key);
        }
        self.inner.policy_set(key, value, now)
    }

    fn reserved_policy_set(
        &self,
        cap: &crate::proof::ProofCap,
        key: &str,
        value: Option<&str>,
        now: i64,
    ) -> Result<()> {
        self.inner.reserved_policy_set(cap, key, value, now)
    }

    fn mark_label_sealed_converting(&self, label: &str, now: i64) -> Result<usize> {
        if let Some(hook) = self.before_policy_set.borrow().as_ref() {
            hook(&format!("sealed:{label}"));
        }
        self.inner.mark_label_sealed_converting(label, now)
    }

    fn record_audit_bounded(
        &self,
        entry: &crate::store::NewAudit,
        bound: &crate::store::AuditBound,
        now: i64,
    ) -> Result<bool> {
        self.inner.record_audit_bounded(entry, bound, now)
    }

    fn atomically(&self, act: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        // a verdict is written inside this transaction (#2513), so a test that races it pauses here, before the lock
        self.run_before_verdict_write();
        let hook = self.before_atomically.borrow_mut().take();
        if let Some(hook) = hook {
            hook();
        }
        self.inner.atomically(act)
    }

    fn policy_list(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        self.policy_reads.borrow_mut().push(prefix.to_string());
        self.inner.policy_list(prefix)
    }

    fn record_refusal(&self, entry: &crate::store::NewRefusal, now: i64) -> Result<()> {
        self.inner.record_refusal(entry, now)
    }

    fn record_refusal_unless_recent(
        &self,
        entry: &crate::store::NewRefusal,
        now: i64,
        window_secs: i64,
    ) -> Result<bool> {
        if let Some(hook) = self.in_refusal_window.borrow().as_ref() {
            hook();
        }
        self.inner
            .record_refusal_unless_recent(entry, now, window_secs)
    }

    fn refusals(&self, limit: usize) -> Result<Vec<crate::domain::RefusalRecord>> {
        self.inner.refusals(limit)
    }

    fn refusals_of(&self, member: &str, limit: usize) -> Result<Vec<crate::domain::RefusalRecord>> {
        self.inner.refusals_of(member, limit)
    }

    fn refusal_rules_since(&self, member: &str, since: i64) -> Result<Vec<(String, String)>> {
        let rules = self.inner.refusal_rules_since(member, since);
        if let Some(hook) = self.in_refusal_window.borrow().as_ref() {
            hook();
        }
        rules
    }

    fn record_audit(&self, entry: &NewAudit, now: i64) -> Result<()> {
        if self.fail_crossing_audit.get() && entry.action == "crossing" {
            return Err(Error::Backend("store down".into()));
        }
        if self.fail_verdict_audit.get() && matches!(entry.action, "reviewer" | "judge") {
            return Err(Error::Backend("store down".into()));
        }
        self.inner.record_audit(entry, now)
    }

    fn audit_log(&self, limit: usize) -> Result<Vec<crate::domain::AuditRecord>> {
        self.inner.audit_log(limit)
    }

    fn audit_page(&self, limit: usize, only: Option<&str>) -> Result<crate::store::AuditPage> {
        self.inner.audit_page(limit, only)
    }

    fn last_audit_ts(&self, action: &str, target: &str, since: i64) -> Result<Option<i64>> {
        self.inner.last_audit_ts(action, target, since)
    }
}

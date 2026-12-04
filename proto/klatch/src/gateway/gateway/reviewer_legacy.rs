//! Frozen copy of the pre-refactor `review_next` and `held_quote` of `reviewer.rs` (#1441, code health), test only: the
//! differential tests in `tests/reviewer_diff.rs` compare the live reviewer view against it. Never edit this file; it is
//! the reference the refactor must match byte for byte.
#![allow(dead_code)]

use super::*;

fn held_quote_old(flag: &str, text: &str) -> Option<String> {
    if !flag.contains("screen:injection") {
        return None;
    }
    let excerpt = crate::domain::injection_excerpt(text)?;
    let shown = crate::domain::safe_clip(&excerpt.replace('"', "'"), QUOTE_MAX);
    Some(format!("quoted data: \"{shown}\""))
}

impl<S: Store> Gateway<S> {
    pub(in crate::gateway::gateway) fn review_next_old(
        &self,
        who: &Principal,
    ) -> Result<Option<ReviewItem>> {
        self.admit_review(who, &Operation::ReviewNext)?;
        let mut pages = PendingPages::new();
        while let Some(page) = pages.next(&self.store)? {
            for q in page {
                if self.check_clearance(who, &q.room).is_err() || !self.may_see_target(who, &q) {
                    continue;
                }
                if let Some(mut item) = load_item(&self.store, &q)? {
                    if !q.to_room.is_empty() {
                        item.to_label = self.room_label(&q.to_room)?;
                    }
                    if !q.detail.is_empty() {
                        item.reason = format!("{}; judge flag (data): {}", item.reason, q.detail);
                        if let Some(quote) = held_quote_old(&q.detail, &item.text) {
                            item.reason = format!("{}; {quote}", item.reason);
                        }
                    }
                    return Ok(Some(item));
                }
            }
        }
        Ok(None)
    }
}

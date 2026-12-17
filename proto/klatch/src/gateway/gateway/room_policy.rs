//! The policy rows that belong to a room or to the whole store (the label chain, the cap, a room's label and its
//! direct-message record), held while one pass over a room's members or messages runs (#2973). A pass asks about them
//! once per member or message; they are read once instead. Nothing about one member is ever held here (stops,
//! clearance, grants, roles are read every time), and nothing outlives the pass, so the next command reads all of it
//! again. A pass that holds them must not write them.

use super::*;
use std::collections::HashMap;

pub(super) type HeldRows = std::cell::RefCell<Option<HashMap<String, Option<String>>>>;

/// Holds the rows until dropped. A pass inside another pass shares the outer one's.
pub(super) struct RoomPolicyHeld<'a> {
    rows: &'a HeldRows,
    outermost: bool,
}

impl Drop for RoomPolicyHeld<'_> {
    fn drop(&mut self) {
        if self.outermost {
            *self.rows.borrow_mut() = None;
        }
    }
}

impl<S: Store> Gateway<S> {
    pub(super) fn hold_room_policy(&self) -> RoomPolicyHeld<'_> {
        let mut rows = self.held_room_policy.borrow_mut();
        let outermost = rows.is_none();
        rows.get_or_insert_default();
        RoomPolicyHeld {
            rows: &self.held_room_policy,
            outermost,
        }
    }

    /// A room-level or store-level policy row: from the pass that holds them, else from the store.
    pub(super) fn room_policy(&self, key: &str) -> Result<Option<String>> {
        if let Some(value) = self
            .held_room_policy
            .borrow()
            .as_ref()
            .and_then(|rows| rows.get(key))
        {
            return Ok(value.clone());
        }
        let value = self.store.policy_get(key)?;
        if let Some(rows) = self.held_room_policy.borrow_mut().as_mut() {
            rows.insert(key.to_string(), value.clone());
        }
        Ok(value)
    }
}

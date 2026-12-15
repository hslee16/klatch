//! #2854: a typed name that equals the name of a member who holds a credential (a `credentials` row) is not that
//! member. Role, clearance and sealed-label keys are looked up by name, so the typed name would get the credentialed
//! member's standing. It is accepted but renamed: it gets a suffix, and the new name has no role, clearance or
//! label keys, like any unverified member. The standing follows the credential, not the name.

use super::*;
use crate::domain::Attribution;

/// The longest a member name may be.
const MAX_MEMBER_LEN: usize = 40;

/// What follows the typed name in its new name.
const SUFFIX: &str = "unverified";

impl<S: Store> Gateway<S> {
    /// `who` as it may act (see `unshadow`).
    pub(crate) fn unshadowed(&self, who: Principal) -> Result<Principal> {
        unshadow(&self.store, who)
    }
}

/// `who` as it may act: unchanged when it is verified or when no credential is held under its name, else renamed
/// to a name no credential holds (`NAME-unverified`, then `NAME-unverified-2` and up). A credential that was
/// revoked or has expired still holds its name. The rename is stable: the same typed name gets the same new name.
pub fn unshadow(store: &dyn Store, who: Principal) -> Result<Principal> {
    if who.attribution == Attribution::Verified || store.credential(&who.member)?.is_none() {
        return Ok(who);
    }
    let mut count = 1;
    loop {
        let tail = if count == 1 {
            format!("-{SUFFIX}")
        } else {
            format!("-{SUFFIX}-{count}")
        };
        let stem: String = who
            .member
            .chars()
            .take(MAX_MEMBER_LEN.saturating_sub(tail.len()))
            .collect();
        let name = format!("{stem}{tail}");
        if store.credential(&name)?.is_none() {
            return Ok(Principal::unattributed(&name));
        }
        count += 1;
    }
}

/// What to tell a typed user whose name was changed: the new name and why. It repeats the typed name, which is the
/// user's own text and valid by now.
pub fn shadow_notice(typed: &str, now_named: &str) -> String {
    format!(
        "the name {typed} belongs to a member who holds a credential, and a typed name proves nothing, so you act as \
         {now_named} instead, with no role, clearance or sealed-label keys (an unverified member). To act as {typed}, \
         use its key bundle (KLATCH_IDENTITY_FILE)."
    )
}

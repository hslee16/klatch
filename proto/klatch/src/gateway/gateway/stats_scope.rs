//! The stats credential (#3067, decided on #3065): the human issues it for a list of rooms, and it reads the counts of
//! those rooms and nothing else. It is its own kind of credential, kept apart from the members' ones, and no `Principal`
//! is ever made from it: every other method of the gateway needs one, so this token can reach none of them.

use super::*;
use crate::domain::{
    DM_PREFIX, ROOM_STATS_TOP, RoomStats, STATS_SCOPE_MAX_ROOMS, ScopeStats, StatsOptions,
};
use crate::keys::Token;
use std::collections::HashMap;

/// The longest a cached answer may be kept, whatever floor is asked for.
pub const STATS_FLOOR_MAX_SECS: i64 = 300;

/// The seconds a credential gets the same answer again when nothing sets another floor.
pub const STATS_FLOOR_DEFAULT_SECS: i64 = 5;

/// A stats credential as an administrator sees it: no hash, and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsCredentialInfo {
    pub member: String,
    pub rooms: Vec<String>,
    pub issued: i64,
    pub expires: i64,
    /// `live`, `expired` or `revoked`.
    pub state: &'static str,
}

/// The last answer of each credential and room filter, kept for the floor. The key holds the token's hash, so a
/// reissued credential never reads an earlier one's answer.
pub(super) type StatsCache = std::cell::RefCell<HashMap<(Vec<u8>, Option<String>), ScopeStats>>;

fn refused(reason: &str) -> Error {
    Error::Refused {
        rule: "credential".into(),
        reason: reason.into(),
    }
}

/// The rooms of a new credential: at least one, each a plain room that is no direct message, once each and in order.
fn listed(rooms: &[String]) -> Result<Vec<String>> {
    let mut rooms = rooms.to_vec();
    rooms.sort();
    rooms.dedup();
    if rooms.is_empty() || rooms.len() > STATS_SCOPE_MAX_ROOMS {
        return Err(Error::Invalid(format!(
            "a stats credential lists 1 to {STATS_SCOPE_MAX_ROOMS} rooms"
        )));
    }
    if rooms
        .iter()
        .any(|r| !valid_name(r) || r.starts_with(DM_PREFIX))
    {
        return Err(Error::Invalid(
            "a stats credential lists room names, and never a direct message room".into(),
        ));
    }
    Ok(rooms)
}

impl<S: Store> Gateway<S> {
    /// Issue a stats credential for `rooms` and return its token. It lives `ttl` seconds from issue and is never
    /// renewed. It sets no clearance and joins no room.
    pub fn admin_issue_stats_credential(
        &self,
        who: &Principal,
        member: &str,
        rooms: &[String],
        ttl: i64,
    ) -> Result<Token> {
        if !valid_name(member) || crate::domain::is_reserved_name(member) {
            return Err(Error::Invalid(format!(
                "not a usable name: {}",
                shown(member)
            )));
        }
        let rooms = listed(rooms)?;
        if !(1..=workers::MAX_CREDENTIAL_TTL_SECS).contains(&ttl) {
            return Err(Error::Invalid(format!(
                "a credential lives from 1 second to {} seconds",
                workers::MAX_CREDENTIAL_TTL_SECS
            )));
        }
        let token =
            Token::generate().map_err(|e| Error::Backend(format!("no random source: {e}")))?;
        self.administer(who, ("issue-stats-credential", member), |now| {
            self.store.issue_stats_credential(
                &crate::store::NewStatsCredential {
                    member,
                    token_hash: &token.hash(),
                    rooms: &rooms,
                    ttl,
                },
                now,
            )?;
            Ok(format!("rooms={} ttl={ttl}s", rooms.join(",")))
        })?;
        Ok(token)
    }

    /// Every stats credential and where it stands.
    pub fn admin_stats_credentials(&self, who: &Principal) -> Result<Vec<StatsCredentialInfo>> {
        check_member(who)?;
        self.check_guard(who, &Operation::admin("credentials", ""))?;
        let now = self.now();
        Ok(self
            .store
            .stats_credentials()?
            .into_iter()
            .map(|c| StatsCredentialInfo {
                state: if c.revoked {
                    "revoked"
                } else if now >= c.expires {
                    "expired"
                } else {
                    "live"
                },
                member: c.member,
                rooms: c.rooms,
                issued: c.issued,
                expires: c.expires,
            })
            .collect())
    }

    /// The counts of the rooms a stats credential lists, or of the one asked for. The credential is checked on every
    /// call, before the cache: a revoked or expired one reads nothing. A room that is not listed gets one fixed
    /// sentence, the same whether it exists or not. Each answer, cached or not, is counted in the day's audit row, and
    /// an answer that cannot be counted is not given.
    pub fn scope_stats(
        &self,
        member: &str,
        token: &Token,
        room: Option<&str>,
        floor: i64,
    ) -> Result<ScopeStats> {
        let now = self.now();
        let found = self.check_stats_credential(member, token, now);
        if let Err(e) = &found
            && self.credential_refusal_may_write()
        {
            self.note_refusal(&Principal::unattributed(member), ("", "credential"), e);
        }
        let record = found?;
        if room.is_some_and(|r| !record.rooms.iter().any(|l| l == r)) {
            return Err(Error::Refused {
                rule: "stats-scope".into(),
                reason: "that room is not in this credential's stats scope".into(),
            });
        }
        let floor = floor.clamp(0, STATS_FLOOR_MAX_SECS);
        let key = (record.token_hash, room.map(str::to_string));
        let cached = self.stats_cache.borrow().get(&key).cloned();
        let answer = match cached.filter(|a| now >= a.now && now - a.now < floor) {
            Some(answer) => answer,
            None => self.read_scope(&record.rooms, room, now)?,
        };
        self.store.note_stats_read(member, now)?;
        let mut cache = self.stats_cache.borrow_mut();
        cache.retain(|_, a| now - a.now < floor);
        cache.insert(key, answer.clone());
        Ok(answer)
    }

    /// The live stats credential `token` proves for `member`. The token is checked first, so a caller without it
    /// learns nothing about the credential.
    fn check_stats_credential(
        &self,
        member: &str,
        token: &Token,
        now: i64,
    ) -> Result<crate::store::StatsCredentialRecord> {
        if !valid_name(member) {
            return Err(refused("the credential is not valid"));
        }
        let record = self
            .store
            .stats_credential(member)?
            .filter(|r| token.matches(&r.token_hash))
            .ok_or_else(|| refused("the credential is not valid"))?;
        if record.revoked {
            return Err(refused("the credential was revoked"));
        }
        if now >= record.expires {
            return Err(refused("the credential expired"));
        }
        Ok(record)
    }

    fn read_scope(&self, listed: &[String], only: Option<&str>, now: i64) -> Result<ScopeStats> {
        let rooms = listed
            .iter()
            .filter(|r| only.is_none_or(|o| o == r.as_str()))
            .filter(|r| !r.starts_with(DM_PREFIX))
            .map(|room| {
                let opts = StatsOptions {
                    room: Some(room.clone()),
                    since: None,
                    top: ROOM_STATS_TOP,
                    now,
                };
                Ok(RoomStats::from_usage(
                    room,
                    &self.store.usage_stats_of(&opts)?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(ScopeStats { now, rooms })
    }
}

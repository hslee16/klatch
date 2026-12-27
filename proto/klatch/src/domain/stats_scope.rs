//! What a stats credential reads (#3067, tier 3): the room figures of each room it lists, and their sums. A sum is a
//! number over the listed rooms and never names a member: there is no cross-room profile of anyone.

use super::RoomStats;
use std::fmt::Write;

/// The version of the JSON answer. Fields are only ever added.
pub const SCOPE_STATS_VERSION: i64 = 1;

/// The most rooms one stats credential lists.
pub const STATS_SCOPE_MAX_ROOMS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeStats {
    /// The moment the numbers were taken.
    pub now: i64,
    pub rooms: Vec<RoomStats>,
}

impl ScopeStats {
    fn totals(&self) -> [(&'static str, i64); 11] {
        let sum = |f: fn(&RoomStats) -> i64| self.rooms.iter().map(f).sum::<i64>();
        [
            ("rooms", self.rooms.len() as i64),
            ("messages", sum(|r| r.messages)),
            ("asks_created", sum(|r| r.asks_created)),
            ("asks_answered", sum(|r| r.asks_answered)),
            ("asks_closed", sum(|r| r.asks_closed)),
            ("asks_reopened", sum(|r| r.asks_reopened)),
            ("asks_unresolved", sum(|r| r.asks_unresolved)),
            ("claims_live", sum(|r| r.claims_live)),
            ("leases_expired", sum(|r| r.leases_expired)),
            ("mentions", sum(|r| r.mentions)),
            ("mentions_replied", sum(|r| r.mentions_replied)),
        ]
    }

    #[cfg(feature = "client")]
    pub fn to_json(&self) -> serde_json::Value {
        let totals: serde_json::Map<String, serde_json::Value> = self
            .totals()
            .into_iter()
            .map(|(k, n)| (k.to_string(), n.into()))
            .collect();
        serde_json::json!({
            "version": SCOPE_STATS_VERSION,
            "now": self.now,
            "rooms": self.rooms.iter().map(RoomStats::to_json).collect::<Vec<_>>(),
            "totals": totals,
        })
    }

    /// The totals, then each room as `klatch stats ROOM` prints it.
    pub fn to_text(&self) -> String {
        let mut o = String::from("stats scope (counts only, no message text)\ntotals:");
        for (name, n) in self.totals() {
            write!(o, " {name}={n}").expect("writing to a String");
        }
        o.push('\n');
        for room in &self.rooms {
            o.push('\n');
            o.push_str(&room.to_text());
        }
        o
    }
}

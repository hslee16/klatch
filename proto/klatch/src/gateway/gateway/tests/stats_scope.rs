//! #3067, tier 3: a credential the human issues reads the counts of the rooms it lists, and nothing else. No principal
//! is ever made from it, a room it does not list is invisible, and no message text or reason reaches the numbers.

use super::*;
use crate::keys::Token;

const FLOOR: i64 = 5;

fn rooms(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

/// Two rooms with words and names that must not cross: `seen` is listed, `hidden` is not.
fn world() -> (Gateway<SpyStore>, Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    g.join(&alice(), "seen").unwrap();
    g.join(&bob(), "seen").unwrap();
    g.post(&alice(), "seen", "SECRETWORDS in a message")
        .unwrap();
    g.post(&bob(), "seen", "seeking: SECRETASK a helper")
        .unwrap();
    g.claim(
        &alice(),
        "seen",
        &ClaimSpec::new("src/a.rs", 600, "SECRETREASON"),
    )
    .unwrap();
    let zed = Principal::unattributed("zed-only-there");
    g.join(&zed, "hidden").unwrap();
    g.post(&zed, "hidden", "HIDDENWORDS").unwrap();
    (g, t)
}

fn issue(g: &Gateway<SpyStore>, member: &str, list: &[&str]) -> Token {
    g.admin_issue_stats_credential(&admin(), member, &rooms(list), 3600)
        .unwrap()
}

#[test]
fn it_reads_the_counts_of_the_listed_rooms_only_and_no_text() {
    let (g, _) = world();
    let token = issue(&g, "orch", &["seen"]);
    let s = g.scope_stats("orch", &token, None, FLOOR).unwrap();
    assert_eq!(s.rooms.len(), 1);
    assert_eq!(s.rooms[0].room, "seen");
    assert_eq!(s.rooms[0].messages, 2);
    assert_eq!(s.rooms[0].claims_live, 1);
    for shown in [s.to_text(), s.to_json().to_string()] {
        assert!(shown.contains("alice"), "per-member counts: {shown}");
        for leak in [
            "SECRETWORDS",
            "SECRETASK",
            "SECRETREASON",
            "HIDDENWORDS",
            "zed-only-there",
            "hidden",
            "src/a.rs",
        ] {
            assert!(!shown.contains(leak), "leaked {leak}: {shown}");
        }
    }
}

#[test]
fn totals_are_sums_without_a_member_name() {
    let (g, _) = world();
    let token = issue(&g, "orch", &["seen", "hidden"]);
    let s = g.scope_stats("orch", &token, None, FLOOR).unwrap();
    let totals = s.to_json()["totals"].clone();
    assert_eq!(totals["rooms"], 2);
    assert_eq!(totals["messages"], 3);
    assert_eq!(totals["asks_created"], 1);
    for name in ["alice", "bob", "zed-only-there"] {
        assert!(!totals.to_string().contains(name), "{totals}");
    }
}

#[test]
fn a_room_not_listed_is_invisible_and_the_refusal_names_nothing() {
    let (g, _) = world();
    let token = issue(&g, "orch", &["seen"]);
    let there = g
        .scope_stats("orch", &token, Some("hidden"), FLOOR)
        .unwrap_err()
        .to_string();
    let nowhere = g
        .scope_stats("orch", &token, Some("no-such-room"), FLOOR)
        .unwrap_err()
        .to_string();
    assert_eq!(there, nowhere);
    for leak in ["hidden", "zed", "seen", "orch"] {
        assert!(!there.contains(leak), "{there}");
    }
}

#[test]
fn a_worker_credential_and_a_wrong_token_are_refused() {
    let (g, _) = world();
    let spec = crate::gateway::CredentialSpec {
        member: "w-1",
        clearance: "public",
        ttl: 3600,
        max_life: None,
        parent: None,
    };
    let worker = g.admin_issue_credential(&admin(), &spec).unwrap();
    assert!(is_refused(g.scope_stats("w-1", &worker, None, FLOOR)));
    let token = issue(&g, "orch", &["seen"]);
    assert!(is_refused(g.scope_stats("orch", &worker, None, FLOOR)));
    assert!(is_refused(g.scope_stats("other", &token, None, FLOOR)));
}

#[test]
fn a_stats_token_is_no_member_credential() {
    let (g, _) = world();
    let token = issue(&g, "orch", &["seen"]);
    assert!(is_refused(g.verify_credential("orch", &token)));
}

#[test]
fn revoking_and_expiry_stop_reads_at_once_even_inside_the_floor() {
    let (g, t) = world();
    let token = issue(&g, "orch", &["seen"]);
    g.scope_stats("orch", &token, None, FLOOR).unwrap();
    g.admin_revoke_credential(&admin(), "orch").unwrap();
    assert!(is_refused(g.scope_stats("orch", &token, None, FLOOR)));
    let again = issue(&g, "orch", &["seen"]);
    g.scope_stats("orch", &again, None, FLOOR).unwrap();
    t.set(t.get() + 3600);
    assert!(is_refused(g.scope_stats("orch", &again, None, FLOOR)));
}

#[test]
fn a_result_is_cached_for_the_floor() {
    let (g, t) = world();
    let token = issue(&g, "orch", &["seen"]);
    let first = g.scope_stats("orch", &token, None, FLOOR).unwrap();
    g.post(&alice(), "seen", "one more").unwrap();
    t.set(t.get() + FLOOR - 1);
    assert_eq!(g.scope_stats("orch", &token, None, FLOOR).unwrap(), first);
    t.set(t.get() + 1);
    let later = g.scope_stats("orch", &token, None, FLOOR).unwrap();
    assert_eq!(later.rooms[0].messages, 3);
}

#[test]
fn a_reissued_credential_never_reads_the_earlier_ones_cache() {
    let (g, _) = world();
    let wide = issue(&g, "orch", &["seen", "hidden"]);
    g.scope_stats("orch", &wide, None, FLOOR).unwrap();
    g.admin_revoke_credential(&admin(), "orch").unwrap();
    let narrow = issue(&g, "orch", &["seen"]);
    let s = g.scope_stats("orch", &narrow, None, FLOOR).unwrap();
    assert_eq!(s.rooms.len(), 1);
}

#[test]
fn reads_make_one_audit_row_per_credential_per_day() {
    let (g, t) = world();
    let token = issue(&g, "orch", &["seen"]);
    let reads = |g: &Gateway<SpyStore>| {
        g.store
            .audit_log(1_000)
            .unwrap()
            .into_iter()
            .filter(|a| a.action == "stats-read")
            .map(|a| (a.target, a.detail))
            .collect::<Vec<_>>()
    };
    for _ in 0..3 {
        g.scope_stats("orch", &token, None, FLOOR).unwrap();
        t.set(t.get() + 1);
    }
    assert_eq!(
        reads(&g),
        vec![("orch".to_string(), "reads=3 last=1002".to_string())]
    );
    // the next UTC day is its own row
    t.set(86_400 + 5);
    let again = issue(&g, "second", &["seen"]);
    g.scope_stats("second", &again, None, FLOOR).unwrap();
    assert_eq!(reads(&g).len(), 2);
}

/// The clock of the test above is smaller than a day, where a wrong day start still finds its row.
#[test]
fn reads_at_a_real_date_share_the_row_of_their_day() {
    let (g, t) = world();
    t.set(1_800_000_000);
    let token = issue(&g, "orch", &["seen"]);
    for _ in 0..2 {
        g.scope_stats("orch", &token, None, FLOOR).unwrap();
        t.set(t.get() + 1);
    }
    let rows: Vec<String> = g
        .store
        .audit_log(1_000)
        .unwrap()
        .into_iter()
        .filter(|a| a.action == "stats-read")
        .map(|a| a.detail)
        .collect();
    assert_eq!(rows, ["reads=2 last=1800000001"]);
}

#[test]
fn issuing_refuses_what_it_should() {
    let (g, _) = world();
    let issue = |who: &str, list: &[&str], ttl: i64| {
        g.admin_issue_stats_credential(&admin(), who, &rooms(list), ttl)
    };
    let many: Vec<String> = (0..65).map(|i| format!("r{i}")).collect();
    assert!(issue("orch", &[], 3600).is_err());
    assert!(issue("orch", &["bad room"], 3600).is_err());
    assert!(issue("orch", &["dm.alice.bob"], 3600).is_err());
    assert!(issue("orch", &["seen"], 0).is_err());
    assert!(issue("orch", &["seen"], 31 * 24 * 3600).is_err());
    assert!(issue("human", &["seen"], 3600).is_err());
    assert!(
        g.admin_issue_stats_credential(&admin(), "orch", &many, 3600)
            .is_err()
    );
    issue("orch", &["seen"], 3600).unwrap();
    assert!(
        issue("orch", &["hidden"], 3600).is_err(),
        "one live at a time"
    );
}

#[test]
fn the_listing_shows_the_rooms_and_the_state() {
    let (g, _) = world();
    issue(&g, "orch", &["seen", "hidden"]);
    let list = g.admin_stats_credentials(&admin()).unwrap();
    assert_eq!(list[0].member, "orch");
    assert_eq!(list[0].rooms, rooms(&["hidden", "seen"]));
    assert_eq!(list[0].state, "live");
    g.admin_revoke_credential(&admin(), "orch").unwrap();
    assert_eq!(
        g.admin_stats_credentials(&admin()).unwrap()[0].state,
        "revoked"
    );
}

#[test]
fn the_json_has_a_version_and_a_fixed_shape() {
    let (g, _) = world();
    let token = issue(&g, "orch", &["seen"]);
    let v = g
        .scope_stats("orch", &token, None, FLOOR)
        .unwrap()
        .to_json();
    let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&v), ["version", "now", "rooms", "totals"]);
    assert_eq!(v["version"], 1);
    assert_eq!(
        keys(&v["totals"]),
        [
            "rooms",
            "messages",
            "asks_created",
            "asks_answered",
            "asks_closed",
            "asks_reopened",
            "asks_unresolved",
            "claims_live",
            "leases_expired",
            "mentions",
            "mentions_replied",
        ]
    );
}

/// The whole JSON for a seeded store. Fields are only added: rewrite with `KLATCH_WRITE_GOLDEN=1`.
#[test]
fn the_json_matches_the_golden_file() {
    let (g, _) = world();
    let token = issue(&g, "orch", &["seen"]);
    let v = g
        .scope_stats("orch", &token, None, FLOOR)
        .unwrap()
        .to_json();
    let got = format!("{}\n", serde_json::to_string_pretty(&v).unwrap());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/gateway/gateway/tests/golden/stats_scope.json");
    if std::env::var_os("KLATCH_WRITE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &got).unwrap();
    }
    assert_eq!(got, std::fs::read_to_string(&path).unwrap());
}

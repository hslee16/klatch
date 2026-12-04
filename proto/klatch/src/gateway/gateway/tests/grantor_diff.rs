//! Differential test of the room grant path (#1441, code health). `grantor_legacy.rs` is a frozen copy of
//! `grant_room_clearance` and `check_grant_rules` as they were before the rules were split into one check each. On many
//! seeded policies (chain position of the room, the cap, every member's clearance, sealed labels, who is the grantor) and
//! seeded requests (good and bad names, every label) the live path must return the same result, write the same audit and
//! refusal rows and leave the same grants as the legacy one.

use super::*;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn carol() -> Principal {
    Principal::unattributed("carol")
}

const LABELS: [&str; 4] = ["public", "internal", "private", "secret"];

/// One seeded world: the same seed always builds the same gateway and the same request.
fn world(seed: u64) -> (Gateway<SpyStore>, Principal, [String; 3]) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (g, _) = timed();
    let who = [alice(), bob(), carol()];
    for p in &who {
        g.join(p, "lobby").unwrap();
    }
    let creator = if rng.below(10) < 7 { 0 } else { rng.below(3) };
    g.join(&who[creator], "vault").unwrap();
    let _ = g.admin_set_room_label(&admin(), "vault", LABELS[rng.below(4)]);
    let _ = g.admin_set_cap(&admin(), LABELS[[1, 2, 2, 3][rng.below(4)]]);
    let _ = g.admin_set_clearance(&admin(), "alice", LABELS[[1, 2, 2, 2][rng.below(4)]]);
    for m in ["bob", "carol"] {
        let _ = g.admin_set_clearance(&admin(), m, LABELS[rng.below(4)]);
    }
    if rng.below(2) == 0 {
        let _ = g.admin_seal_label_keep_plain(&admin(), LABELS[rng.below(4)]);
    }
    match rng.below(5) {
        0 => g
            .admin_set_room_grantor(&admin(), "vault", "carol", true)
            .unwrap(),
        1 if rng.below(3) == 0 => g
            .admin_set_room_grantor(&admin(), "vault", "alice", false)
            .unwrap(),
        _ => {}
    }
    if rng.below(3) == 0 {
        let held = Some(LABELS[1 + rng.below(2)]);
        let _ = g.admin_set_room_clearance(&admin(), "vault", "carol", held);
    }
    let member = ["bob", "bob", "bob", "carol", "alice", "bad name"][rng.below(6)].to_string();
    let label = [
        "internal", "internal", "private", "private", "public", "secret", "nope",
    ][rng.below(7)]
    .to_string();
    let room = ["vault", "vault", "vault", "vault", "lobby", "bad room!"][rng.below(6)].to_string();
    let asker = [0, 0, 0, 0, 2, 2, 1][rng.below(7)];
    (g, who[asker].clone(), [room, member, label])
}

fn state(g: &Gateway<SpyStore>, r: Result<()>) -> String {
    let grants: Vec<_> = ["alice", "bob", "carol"]
        .iter()
        .map(|m| g.clearance_in(m, "vault"))
        .collect();
    format!("{r:?}|{:?}|{grants:?}", g.store.audit_log(100))
}

#[test]
fn the_live_grant_path_matches_the_legacy_one_on_seeded_worlds() {
    let (mut granted, mut refusals) = (0, std::collections::BTreeSet::new());
    for seed in 0..600 {
        let (old_g, who, [room, member, label]) = world(seed);
        let old = old_g.grant_room_clearance_old(&who, &room, &member, &label);
        let old_state = state(&old_g, old);
        let (live_g, who, [room, member, label]) = world(seed);
        let live = live_g.grant_room_clearance(&who, &room, &member, &label);
        match &live {
            Ok(()) => granted += 1,
            Err(Error::Refused { rule, .. }) => {
                refusals.insert(rule.clone());
            }
            Err(_) => {}
        }
        assert_eq!(old_state, state(&live_g, live), "seed {seed}");
    }
    // the corpus reaches every rule, so a mutation of any of them is noticed
    assert!(granted > 20, "{granted}");
    for rule in [
        "grantor",
        "self-grant",
        "top-level",
        "room-label",
        "own-clearance",
        "sealed-key",
    ] {
        assert!(
            refusals.contains(rule),
            "no seed reached {rule}: {refusals:?}"
        );
    }
}

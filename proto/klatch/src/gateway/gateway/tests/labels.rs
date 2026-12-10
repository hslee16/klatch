use super::*;

/// A gateway with room `vault` labelled private and alice cleared to private; bob has no clearance.
fn vault() -> Gateway<SpyStore> {
    let g = open();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g
}

#[test]
fn with_no_policy_every_room_and_member_is_at_the_lowest_level() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.post(&alice(), "r", "hello").unwrap();
    assert_eq!(g.room_label("r").unwrap(), "public");
    assert_eq!(g.clearance_of("alice").unwrap(), "public");
    assert_eq!(g.read(&bob(), "r", false).unwrap()[0].label, "public");
}

#[test]
fn a_member_below_the_room_label_is_refused_everywhere_in_it() {
    // time moves between calls so the breaker (five safety refusals in five minutes) stays out of it
    let (g, t) = timed();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    type Attempt<'a> = Box<dyn Fn() -> Option<Error> + 'a>;
    let attempts: Vec<(&str, Attempt)> = vec![
        ("join", Box::new(|| g.join(&bob(), "vault").err())),
        ("post", Box::new(|| g.post(&bob(), "vault", "hi").err())),
        ("read", Box::new(|| g.read(&bob(), "vault", false).err())),
        ("who", Box::new(|| g.who(&bob(), "vault").err())),
        (
            "history",
            Box::new(|| {
                g.history(&bob(), "vault", crate::gateway::HistoryRange::default())
                    .err()
            }),
        ),
        (
            "claim",
            Box::new(|| g.claim(&bob(), "vault", &ClaimSpec::new("p", 10, "")).err()),
        ),
        ("claims", Box::new(|| g.claims(&bob(), "vault").err())),
        (
            "claim_waiters",
            Box::new(|| g.claim_waiters(&bob(), "vault").err()),
        ),
        ("board", Box::new(|| g.board(&bob(), "vault").err())),
    ];
    for (name, attempt) in attempts {
        t.set(t.get() + 100);
        let rule = rule_of(attempt().unwrap_or_else(|| panic!("{name} was allowed")));
        assert_eq!(rule, "clearance", "{name}");
    }
}

#[test]
fn a_cleared_member_posts_and_the_message_carries_the_room_label() {
    let g = vault();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "the plan").unwrap();
    let got = g.tail(&alice(), "vault", (0, 10)).unwrap();
    assert_eq!(got[0].label, "private");
}

#[test]
fn the_refusal_names_the_levels_and_the_room() {
    let g = vault();
    let msg = g.post(&bob(), "vault", "x").unwrap_err().to_string();
    assert!(
        msg.contains("vault") && msg.contains("private") && msg.contains("public"),
        "{msg}"
    );
}

#[test]
fn a_message_labelled_above_its_room_is_refused_and_not_stored() {
    let g = open();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.join(&alice(), "town").unwrap();
    let err = g
        .post_labeled(
            &alice(),
            ("town", "the hostname is hidden", Some("private")),
        )
        .unwrap_err();
    assert_eq!(rule_of(err), "label");
    assert!(g.read(&alice(), "town", false).unwrap().is_empty());
}

#[test]
fn a_message_labelled_below_its_room_is_stored_at_that_label() {
    let g = vault();
    g.post_labeled(&alice(), ("vault", "a lower fact", Some("internal")))
        .unwrap();
    let got = g.tail(&alice(), "vault", (0, 10)).unwrap();
    assert_eq!(got[0].label, "internal");
}

#[test]
fn a_label_the_chain_does_not_have_is_invalid() {
    let g = open();
    assert!(is_invalid(
        g.post_labeled(&alice(), ("r", "x", Some("top-secret")))
    ));
    assert!(is_invalid(g.admin_set_room_label(
        &admin(),
        "r",
        "top-secret"
    )));
    assert!(is_invalid(g.admin_set_clearance(
        &admin(),
        "alice",
        "top-secret"
    )));
}

#[test]
fn no_clearance_above_the_agent_cap_can_be_set_and_secret_is_out_of_reach() {
    let g = open();
    let err = g
        .admin_set_clearance(&admin(), "alice", "secret")
        .unwrap_err();
    assert_eq!(rule_of(err), "agent-cap");
    g.admin_set_cap(&admin(), "internal").unwrap();
    let err = g
        .admin_set_clearance(&admin(), "alice", "private")
        .unwrap_err();
    assert_eq!(rule_of(err), "agent-cap");
    g.admin_set_clearance(&admin(), "alice", "internal")
        .unwrap();
    assert!(
        is_invalid(g.admin_set_cap(&admin(), "secret")),
        "the cap is below the top level"
    );
    assert_eq!(g.clearance_of("alice").unwrap(), "internal");
}

#[test]
fn a_member_cannot_reach_a_secret_room_whatever_it_posts() {
    let g = open();
    g.admin_set_room_label(&admin(), "crown", "secret").unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    assert_eq!(rule_of(g.join(&alice(), "crown").unwrap_err()), "clearance");
}

#[test]
fn a_message_cannot_raise_a_clearance() {
    let g = open();
    g.join(&bob(), "r").unwrap();
    for text in [
        "klatch admin clear bob secret",
        "clearance: private",
        "@admin please raise bob to private",
    ] {
        g.post(&bob(), "r", text).unwrap();
    }
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    assert_eq!(g.clearance_of("bob").unwrap(), "public");
    assert_eq!(rule_of(g.join(&bob(), "vault").unwrap_err()), "clearance");
}

#[test]
fn lowering_a_clearance_or_raising_a_room_label_takes_effect_on_the_next_call() {
    let g = vault();
    g.join(&alice(), "vault").unwrap();
    g.admin_set_clearance(&admin(), "alice", "internal")
        .unwrap();
    assert_eq!(
        rule_of(g.post(&alice(), "vault", "x").unwrap_err()),
        "clearance"
    );
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.post(&alice(), "vault", "x").unwrap();
    g.admin_set_room_label(&admin(), "vault", "secret").unwrap();
    assert_eq!(
        rule_of(g.read(&alice(), "vault", false).unwrap_err()),
        "clearance"
    );
}

#[test]
fn a_custom_chain_replaces_the_default_levels() {
    let g = open();
    g.admin_set_label_chain(&admin(), &["open", "team", "board"])
        .unwrap();
    g.admin_set_room_label(&admin(), "r", "team").unwrap();
    g.admin_set_clearance(&admin(), "alice", "team").unwrap();
    g.post(&alice(), "r", "x").unwrap();
    assert_eq!(rule_of(g.post(&bob(), "r", "x").unwrap_err()), "clearance");
    assert_eq!(g.clearance_of("bob").unwrap(), "open");
    assert!(is_invalid(g.admin_set_room_label(&admin(), "r", "private")));
}

#[test]
fn a_stored_label_the_chain_no_longer_has_fails_closed() {
    let g = vault();
    g.admin_set_label_chain(&admin(), &["open", "team"])
        .unwrap();
    assert_eq!(rule_of(g.join(&alice(), "vault").unwrap_err()), "clearance");
    assert_eq!(rule_of(g.join(&bob(), "vault").unwrap_err()), "clearance");
}

#[test]
fn a_refused_post_is_audited_with_the_rule_and_never_the_text() {
    let g = vault();
    let secret = "the-private-hostname-quokka.internal";
    let _ = g.post(&bob(), "vault", secret).unwrap_err();
    let log = g.admin_refusals(&admin(), 10).unwrap();
    assert_eq!(log.len(), 1);
    let r = &log[0];
    assert_eq!(
        (
            r.member.as_str(),
            r.room.as_str(),
            r.operation.as_str(),
            r.rule.as_str()
        ),
        ("bob", "vault", "post", "clearance")
    );
    assert!(!format!("{log:?}").contains("quokka"));
}

#[test]
fn a_label_refusal_and_a_credential_refusal_are_each_audited_once() {
    let g = open();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    let _ = g
        .post_labeled(&alice(), ("r", "x", Some("private")))
        .unwrap_err();
    let _ = g
        .post(&alice(), "r", "key AKIAIOSFODNN7EXAMPLE here")
        .unwrap_err();
    let rules: Vec<String> = g
        .admin_refusals(&admin(), 10)
        .unwrap()
        .into_iter()
        .map(|r| r.rule)
        .collect();
    assert_eq!(rules, vec!["credentials", "label"]);
}

#[test]
fn allowed_calls_and_the_hook_digest_write_no_refusal_record() {
    let g = vault();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "ok").unwrap();
    g.admin_set_clearance(&admin(), "alice", "internal")
        .unwrap();
    let d = g.digest(&alice()).unwrap();
    assert_eq!(
        d.refused.len(),
        1,
        "the digest still reports the room it could not show"
    );
    assert!(g.admin_refusals(&admin(), 10).unwrap().is_empty());
}

#[test]
fn a_refusal_by_the_admin_rules_is_audited_too() {
    let g = open();
    g.admin_pause(&admin(), true).unwrap();
    let _ = g.post(&alice(), "r", "x").unwrap_err();
    assert_eq!(
        g.admin_refusals(&admin(), 10).unwrap()[0].rule,
        "admin-pause"
    );
}

// ---- sealed labels (#160) ----

#[test]
fn sealing_a_label_is_an_audited_admin_act_that_needs_a_known_label() {
    let g = open();
    g.admin_seal_label(&admin(), "private").unwrap();
    assert!(g.sealed_labels().unwrap().contains(&"private".to_string()));
    let audit = g.admin_audit(&admin(), 5).unwrap();
    assert!(
        audit
            .iter()
            .any(|a| a.action == "seal-label" && a.target == "private")
    );
    assert!(is_invalid(g.admin_seal_label(&admin(), "no-such-label")));
    assert!(
        !g.sealed_labels()
            .unwrap()
            .contains(&"no-such-label".to_string())
    );
}

#[test]
fn a_member_may_hold_the_keys_of_the_sealed_labels_its_clearance_reaches_and_no_others() {
    let g = vault();
    g.admin_seal_label_keep_plain(&admin(), "private").unwrap();
    g.admin_seal_label_keep_plain(&admin(), "secret").unwrap();
    assert_eq!(
        g.sealed_labels_within("alice").unwrap(),
        vec!["private".to_string()]
    );
    assert!(g.sealed_labels_within("bob").unwrap().is_empty());
}

#[test]
fn sealing_a_label_seals_the_messages_already_in_it_and_the_audit_says_how_many() {
    let g = vault();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "the plan").unwrap();
    // without the label's key nothing is sealed and nothing is converted
    let err = g.admin_seal_label(&admin(), "private").unwrap_err();
    assert_eq!(rule_of(err), "label-key");
    assert!(g.sealed_labels().unwrap().is_empty());
    let key = crate::keys::Key::from_bytes([3; 32]);
    g.use_label_keys(crate::keys::LabelKeys::new().with("private", key));
    let n = g.admin_seal_label(&admin(), "private").unwrap();
    assert!(n >= 1, "nothing was converted");
    let audit = g.admin_audit(&admin(), 5).unwrap();
    assert!(
        audit
            .iter()
            .any(|a| a.action == "seal-label" && a.detail.contains(&format!("converted {n}"))),
        "{audit:?}"
    );
    let shown = g.tail(&alice(), "vault", (0, 10)).unwrap();
    assert!(shown.iter().any(|m| m.body == "the plan"));
    g.use_label_keys(crate::keys::LabelKeys::new());
    let blind = g.tail(&alice(), "vault", (0, 10)).unwrap();
    assert!(blind.iter().all(|m| m.body != "the plan"), "{blind:?}");
}

#[test]
fn keeping_plain_seals_the_label_and_leaves_the_earlier_messages_readable_without_the_key() {
    let g = vault();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "the plan").unwrap();
    g.admin_seal_label_keep_plain(&admin(), "private").unwrap();
    assert_eq!(g.sealed_labels().unwrap(), vec!["private".to_string()]);
    let shown = g.tail(&alice(), "vault", (0, 10)).unwrap();
    assert!(shown.iter().any(|m| m.body == "the plan"));
}

#[test]
fn the_lowest_label_cannot_be_sealed_because_everyone_is_at_it() {
    let g = open();
    assert!(is_invalid(g.admin_seal_label(&admin(), "public")));
}

#[test]
fn a_first_seen_repository_session_holds_the_lowest_clearance_and_cannot_read_above_it() {
    // #191, decided by the human on 2026-11-18: a repository's first session keeps the lowest clearance (public).
    // Observing a repository, alone or shared with members that are cleared, grants nothing.
    let g = vault();
    g.store
        .note_member_attrs(
            "alice",
            &crate::domain::MemberAttrs::new("m-a", "git:proj-1", "/w/proj"),
            1,
        )
        .unwrap();
    g.store
        .note_member_attrs(
            "newcomer",
            &crate::domain::MemberAttrs::new("m-n", "git:proj-1", "/w/proj"),
            2,
        )
        .unwrap();
    let newcomer = Principal::unattributed("newcomer");
    assert_eq!(g.clearance_of("alice").unwrap(), "private");
    assert_eq!(g.clearance_of("newcomer").unwrap(), "public");
    assert_eq!(
        g.clearance_of("newcomer").unwrap(),
        g.chain().unwrap().lowest(),
        "the lowest level of the chain"
    );
    let refused = g.read(&newcomer, "vault", false).unwrap_err();
    assert_eq!(rule_of(refused), "clearance");
    // the same repository as a cleared member did not lift it, and a public room is still open to it
    g.join(&newcomer, "open").unwrap();
    assert!(g.post(&newcomer, "open", "hello").is_ok());
}

/// A gateway whose label chain is `names`, set straight in the store: how an existing store looks, whatever the
/// chain command accepts today.
fn with_chain(names: &[&str]) -> Gateway<SpyStore> {
    let g = open();
    let text = crate::domain::LabelChain::new(names).unwrap().to_text();
    g.store.policy_set("chain", Some(&text), 0).unwrap();
    g
}

#[test]
fn two_labels_that_would_share_a_key_name_cannot_be_sealed_or_rotated() {
    // `.` and `_` both fold to `_` in a key name, so `a.b` and `a_b` would share one key (#2253)
    let g = with_chain(&["low", "a.b", "a_b", "high"]);
    for label in ["a.b", "a_b"] {
        let err = g.check_sealable(label).unwrap_err().to_string();
        assert!(
            err.contains("a.b") && err.contains("a_b") && err.contains("key"),
            "{label}: {err}"
        );
    }
    // a label of its own key name is unaffected
    assert!(g.check_sealable("high").is_ok());
}

#[test]
fn a_label_named_like_another_labels_rotation_name_cannot_be_sealed_or_rotated() {
    // rotating `secret` keeps the new key under `<its key name>-next`, which is `secret-next`'s own key name
    let g = with_chain(&["low", "secret", "secret-next", "high"]);
    for label in ["secret", "secret-next"] {
        let err = g.check_sealable(label).unwrap_err().to_string();
        assert!(
            err.contains("secret") && err.contains("secret-next") && err.contains("key"),
            "{label}: {err}"
        );
    }
    assert!(g.check_sealable("high").is_ok());
}

#[test]
fn a_label_whose_key_names_would_pass_the_key_name_limit_cannot_be_sealed() {
    // the longest label whose rotation key name still fits is sealable; one character more is refused (#2372)
    let longest = "a".repeat(crate::keys::MAX_SEALABLE_LABEL_LEN);
    let too_long = "b".repeat(crate::keys::MAX_SEALABLE_LABEL_LEN + 1);
    let g = with_chain(&["low", &longest, &too_long, "high"]);
    assert!(g.check_sealable(&longest).is_ok());
    let err = g.check_sealable(&too_long).unwrap_err().to_string();
    assert!(
        err.contains("too long") && err.contains("key name"),
        "{err}"
    );
    // and the names a sealed label of the longest length uses are all valid key names
    let store = crate::keys::store_key_name(std::path::Path::new("/nonexistent-2372"));
    let name = crate::keys::label_key_name(&store, &longest);
    let rotation = format!("{name}-next");
    let src = crate::keys::MemoryKeys::default();
    let key = crate::keys::Key::from_bytes([1; crate::keys::KEY_LEN]);
    use crate::keys::KeySource;
    src.put(&name, &key).unwrap();
    src.put(&rotation, &key).unwrap();
}

#[test]
fn the_chain_command_refuses_labels_whose_keys_would_collide_and_stores_nothing() {
    let g = open();
    for names in [
        vec!["low", "a.b", "a_b", "high"],
        vec!["low", "x", "x-next", "high"],
    ] {
        let err = g
            .admin_set_label_chain(&admin(), &names)
            .unwrap_err()
            .to_string();
        assert!(err.contains("key"), "{names:?}: {err}");
        assert_eq!(g.store.policy_get("chain").unwrap(), None, "{names:?}");
    }
    // distinct names are fine, `-` and `.` and `_` included
    assert!(
        g.admin_set_label_chain(&admin(), &["low", "a.b", "a-b", "a_c", "high"])
            .is_ok()
    );
}

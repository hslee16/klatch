//! The admin acts never hold the passphrase (#2080). CodeQL's cleartext-logging rule keys on identifiers named after a
//! secret, so a routing type called after the passphrase made every printed room, member and label look like the
//! secret. These tests keep the two facts that matter: the proof the acts receive carries nothing, and no routing
//! type or variant is named after the secret.

#[test]
fn the_proof_the_acts_receive_carries_no_secret() {
    assert_eq!(std::mem::size_of::<klatch::proof::AdminProof>(), 0);
}

#[test]
fn no_routing_type_is_named_after_the_secret() {
    for (file, text) in [
        ("route.rs", include_str!("route.rs")),
        ("mod.rs", include_str!("mod.rs")),
    ] {
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let named = code.contains("Passphrase(")
                || code.contains("Passphrase::")
                || code.contains("enum Passphrase");
            assert!(
                !named,
                "{file}:{}: a routing type or variant named after the passphrase taints every printed value in CodeQL (#2080); name it for the act (Gate)",
                n + 1
            );
        }
    }
}

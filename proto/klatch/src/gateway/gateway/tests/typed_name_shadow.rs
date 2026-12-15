//! #2854: a typed name equal to a credentialed member's name is renamed, and the new name has no role, clearance or
//! sealed-label keys. The standing follows the credential, not the name (owner decision 2026-12-15).

use super::*;
use crate::domain::Attribution;

fn spec(member: &str) -> CredentialSpec<'_> {
    CredentialSpec {
        member,
        clearance: "internal",
        ttl: 600,
        max_life: None,
        parent: None,
    }
}

/// carol holds a credential, an integrator role and the clearance `secret` of a sealed label.
fn world() -> Gateway<SpyStore> {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    g.admin_issue_credential(&admin(), &spec("carol")).unwrap();
    g.admin_set_integrator(&admin(), "carol", true).unwrap();
    g
}

fn typed(name: &str) -> Principal {
    Principal::unattributed(name)
}

#[test]
fn a_typed_name_equal_to_a_credentialed_member_is_renamed_with_a_suffix() {
    let g = world();
    let p = g.unshadowed(typed("carol")).unwrap();
    assert_ne!(p.member, "carol");
    assert!(p.member.starts_with("carol-unverified"), "{}", p.member);
    assert_eq!(p.attribution, Attribution::Unattributed);
}

#[test]
fn the_renamed_one_has_no_role_and_the_lowest_clearance() {
    let g = world();
    assert_eq!(g.role_of("carol").unwrap(), Some(Role::Integrator));
    let p = g.unshadowed(typed("carol")).unwrap();
    assert_eq!(g.role_of(&p.member).unwrap(), None);
    assert_eq!(
        g.clearance_of(&p.member).unwrap(),
        g.chain().unwrap().lowest()
    );
    assert!(g.sealed_labels_within(&p.member).unwrap().is_empty());
}

#[test]
fn the_credentialed_member_itself_is_not_renamed() {
    let g = world();
    let p = g.unshadowed(Principal::verified("carol")).unwrap();
    assert_eq!(p.member, "carol");
    assert_eq!(p.attribution, Attribution::Verified);
}

#[test]
fn a_typed_name_that_no_credential_holds_is_kept() {
    let g = world();
    assert_eq!(g.unshadowed(typed("dave")).unwrap().member, "dave");
}

#[test]
fn a_revoked_credential_still_holds_its_name() {
    let g = world();
    g.admin_revoke_credential(&admin(), "carol").unwrap();
    let p = g.unshadowed(typed("carol")).unwrap();
    assert!(p.member.starts_with("carol-unverified"), "{}", p.member);
}

#[test]
fn the_suffix_gives_way_when_a_credential_holds_that_name_too() {
    let g = world();
    g.admin_issue_credential(&admin(), &spec("carol-unverified"))
        .unwrap();
    let p = g.unshadowed(typed("carol")).unwrap();
    assert_ne!(p.member, "carol-unverified");
    assert!(p.member.starts_with("carol-unverified"), "{}", p.member);
}

#[test]
fn a_long_name_is_cut_so_the_new_name_stays_valid() {
    let g = open();
    let long = "c".repeat(40);
    g.admin_issue_credential(&admin(), &spec(&long)).unwrap();
    let p = g.unshadowed(typed(&long)).unwrap();
    assert!(crate::domain::valid_name(&p.member), "{}", p.member);
    assert!(p.member.ends_with("-unverified"), "{}", p.member);
}

#[test]
fn the_same_typed_name_is_renamed_to_the_same_name_each_time() {
    let g = world();
    assert_eq!(
        g.unshadowed(typed("carol")).unwrap(),
        g.unshadowed(typed("carol")).unwrap()
    );
}

#[test]
fn the_notice_says_the_name_was_changed_and_why() {
    let n = super::super::shadow_notice("carol", "carol-unverified");
    assert!(n.contains("carol"), "{n}");
    assert!(n.contains("carol-unverified"), "{n}");
    assert!(n.contains("credential"), "{n}");
    assert!(n.contains("no role") || n.contains("no standing"), "{n}");
    assert!(!n.contains('\u{2014}'));
}

//! #2254: what makes a new CRL file go backwards from the CRL in force, and the two DER fields it is judged by.

use crate::tls_crl::{CrlState, Rollback, rollback};

fn st(issuer: &str, this_update: i64, revoked: usize) -> CrlState {
    CrlState {
        issuer: issuer.as_bytes().to_vec(),
        this_update,
        revoked,
        serials: (0..revoked).map(|i| vec![i as u8 + 1]).collect(),
    }
}

#[test]
fn an_older_this_update_is_a_rollback_and_an_equal_or_newer_one_is_not() {
    let force = [st("a", 100, 2)];
    assert_eq!(rollback(&force, &[st("a", 99, 2)]), Some(Rollback::Older));
    assert_eq!(rollback(&force, &[st("a", 100, 2)]), None);
    assert_eq!(rollback(&force, &[st("a", 101, 2)]), None);
}

#[test]
fn fewer_revoked_certificates_is_a_rollback_even_when_newer() {
    let force = [st("a", 100, 2)];
    assert_eq!(
        rollback(&force, &[st("a", 500, 1)]),
        Some(Rollback::Smaller)
    );
    assert_eq!(
        rollback(&force, &[st("a", 500, 0)]),
        Some(Rollback::Smaller)
    );
    assert_eq!(rollback(&force, &[st("a", 500, 3)]), None);
}

#[test]
fn a_dropped_issuer_is_a_rollback_and_a_new_issuer_is_not() {
    let force = [st("a", 100, 2), st("b", 100, 0)];
    assert_eq!(
        rollback(&force, &[st("a", 100, 2)]),
        Some(Rollback::Dropped)
    );
    assert_eq!(
        rollback(&force, &[st("a", 100, 2), st("b", 100, 0), st("c", 1, 0)]),
        None
    );
}

#[test]
fn nothing_in_force_is_nothing_to_go_back_from() {
    assert_eq!(rollback(&[], &[st("a", 1, 0)]), None);
}

#[test]
fn the_worst_way_is_reported_first_across_issuers() {
    let force = [st("a", 100, 2), st("b", 100, 2)];
    assert_eq!(
        rollback(&force, &[st("a", 100, 1), st("b", 50, 2)]),
        Some(Rollback::Older)
    );
}

/// One DER element with a definite length in its shortest form.
fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match content.len() {
        n if n < 128 => out.push(n as u8),
        n if n < 256 => out.extend([0x81, n as u8]),
        n => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(content);
    out
}

/// A CRL as DER, built by hand: `tbsCertList` with a signature algorithm, the issuer, the two times and the revoked
/// entries, and a dummy signature (the readers under test never look at it).
fn crl_der(revoked: usize) -> Vec<u8> {
    let serials: Vec<u8> = (0..revoked).map(|i| i as u8 + 1).collect();
    crl_der_with(&serials)
}

/// The same, with the given one-byte serials.
fn crl_der_with(serials: &[u8]) -> Vec<u8> {
    let revoked = serials.len();
    let alg = tlv(0x30, &tlv(0x06, &[0x2a, 0x03]));
    let issuer = tlv(
        0x30,
        &tlv(0x31, &tlv(0x30, &[0x06, 0x01, 0x55, 0x0c, 0x01, 0x41])),
    );
    let this = tlv(0x17, b"261101000000Z");
    let next = tlv(0x17, b"261201000000Z");
    let entries: Vec<u8> = (0..revoked)
        .flat_map(|i| {
            tlv(
                0x30,
                &[tlv(0x02, &[serials[i]]), tlv(0x17, b"261102000000Z")].concat(),
            )
        })
        .collect();
    let mut tbs = [alg.clone(), issuer, this, next].concat();
    if revoked > 0 {
        tbs.extend(tlv(0x30, &entries));
    }
    let body = [tlv(0x30, &tbs), alg, tlv(0x03, &[0, 1, 2])].concat();
    tlv(0x30, &body)
}

#[test]
fn the_this_update_and_the_revoked_count_are_read_from_a_crl() {
    use crate::der::{revoked_count_of, this_update_of};
    for n in [0usize, 1, 3, 40] {
        let der = crl_der(n);
        assert_eq!(revoked_count_of(&der), Some(n), "{n} revoked");
        assert_eq!(this_update_of(&der), Ok(1_793_491_200), "{n} revoked");
    }
}

#[test]
fn a_cut_crl_has_no_count_and_no_this_update() {
    use crate::der::{revoked_count_of, this_update_of};
    let mut der = crl_der(3);
    der.truncate(der.len() - 1);
    assert_eq!(revoked_count_of(&der), None);
    assert!(this_update_of(&der).is_err());
}

#[test]
fn a_revoked_entry_that_is_not_a_sequence_has_no_count() {
    use crate::der::revoked_count_of;
    // a list holding an INTEGER where an entry belongs
    let alg = tlv(0x30, &tlv(0x06, &[0x2a, 0x03]));
    let issuer = tlv(
        0x30,
        &tlv(0x31, &tlv(0x30, &[0x06, 0x01, 0x55, 0x0c, 0x01, 0x41])),
    );
    let tbs = [
        alg.clone(),
        issuer,
        tlv(0x17, b"261101000000Z"),
        tlv(0x17, b"261201000000Z"),
        tlv(0x30, &tlv(0x02, &[1])),
    ]
    .concat();
    let der = tlv(
        0x30,
        &[tlv(0x30, &tbs), alg, tlv(0x03, &[0, 1, 2])].concat(),
    );
    assert_eq!(revoked_count_of(&der), None);
}

#[test]
fn a_same_count_list_with_a_different_serial_is_a_rollback() {
    let mut old = st("a", 100, 2);
    old.serials = vec![vec![1], vec![2]];
    let mut swapped = st("a", 200, 2);
    swapped.serials = vec![vec![1], vec![9]];
    assert_eq!(
        rollback(&[old.clone()], &[swapped]),
        Some(Rollback::Smaller)
    );
    // more entries that keep every old serial is not a rollback
    let mut more = st("a", 200, 3);
    more.serials = vec![vec![1], vec![2], vec![9]];
    assert_eq!(rollback(&[old], &[more]), None);
}

#[test]
fn the_serials_of_a_crl_are_read_sorted() {
    use crate::der::revoked_serials_of;
    assert_eq!(revoked_serials_of(&crl_der(0)), Some(vec![]));
    assert_eq!(
        revoked_serials_of(&crl_der_with(&[7, 3, 5])),
        Some(vec![vec![3], vec![5], vec![7]])
    );
}

#[test]
fn a_cut_crl_has_no_serials() {
    use crate::der::revoked_serials_of;
    let mut der = crl_der(3);
    der.truncate(der.len() - 1);
    assert_eq!(revoked_serials_of(&der), None);
}

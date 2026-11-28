//! The unit tests of the client CRL checks (#1796: split from `tls_crl.rs` to keep it under the line cap).

use super::*;

use crate::der_tests::{crl_with, el};

const NOW: i64 = 1_000_000;

/// A CRL of issuer `name` whose nextUpdate is `due` seconds after `NOW` (`None`: no nextUpdate).
fn due(name: &[u8], due: Option<i64>) -> CertificateRevocationListDer<'static> {
    // a UTCTime of the whole epoch is not needed: GeneralizedTime from a day count past 1970 is built by hand
    let time = |secs: i64| {
        let days = secs / 86_400;
        let rest = secs % 86_400;
        // 1970 plus `days` days, as a date, via the civil-from-days algorithm
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        el(
            0x18,
            format!(
                "{y:04}{m:02}{d:02}{:02}{:02}{:02}Z",
                rest / 3600,
                rest / 60 % 60,
                rest % 60
            )
            .as_bytes(),
        )
    };
    let next = due.map(|d| time(NOW + d));
    CertificateRevocationListDer::from(crl_with(name, true, time(0), next, &[]))
}

fn check(
    crls: &[CertificateRevocationListDer<'_>],
    subjects: &[&[u8]],
) -> Result<Vec<(usize, Notice)>> {
    check_cas_and_times(crls, subjects, None, NOW, Path::new("/x/crl.pem"))
}

#[test]
fn a_crl_is_judged_on_its_next_update_at_the_edges() {
    let ca: &[&[u8]] = &[b"ca"];
    let one = |d: i64| check(&[due(b"ca", Some(d))], ca).unwrap();
    // due now or before: expired; one second ahead: soon; exactly seven days: soon; one second more: nothing
    assert_eq!(one(-1), vec![(1, Notice::Expired)]);
    assert_eq!(one(0), vec![(1, Notice::Expired)]);
    assert_eq!(one(1), vec![(1, Notice::ExpiresSoon)]);
    assert_eq!(one(SOON_SECS), vec![(1, Notice::ExpiresSoon)]);
    assert_eq!(one(SOON_SECS + 1), vec![]);
    assert_eq!(one(365 * 86_400), vec![]);
    assert_eq!(SOON_SECS, 7 * 86_400);
}

#[test]
fn a_crl_without_a_next_update_is_refused_and_so_is_one_before_1970() {
    let err = check(&[due(b"ca", None)], &[b"ca"])
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("CRL (number 1) that has no nextUpdate"),
        "{err}"
    );
    assert!(err.contains("not a valid CRL for this server"), "{err}");
    // a time before 1970 (a UTCTime year of 69) in either field
    let early = el(0x17, b"690101000000Z");
    let ok = el(0x17, b"700101000000Z");
    for (this, next) in [(early.clone(), Some(ok.clone())), (ok, Some(early))] {
        let crl = CertificateRevocationListDer::from(crl_with(b"ca", true, this, next, &[]));
        let err = check(&[crl], &[b"ca"]).unwrap_err().to_string();
        assert!(err.contains("before 1970"), "{err}");
    }
}

#[test]
fn a_crl_is_matched_to_a_ca_by_its_whole_subject_name_and_a_stranger_only_warns() {
    let crls = [due(b"ca-b", Some(30 * 86_400))];
    assert!(check(&crls, &[b"ca-a", b"ca-b"]).unwrap().is_empty());
    for subjects in [&[][..], &[&b"ca-"[..]], &[b"ca-b2"], &[b"CA-B"], &[b"ca-a"]] {
        assert_eq!(check(&crls, subjects).unwrap(), vec![(1, Notice::NoCa)]);
    }
    // a stranger that is also expired earns both lines
    let both = [due(b"x", Some(-1))];
    assert_eq!(
        check(&both, &[b"ca"]).unwrap(),
        vec![(1, Notice::NoCa), (1, Notice::Expired)]
    );
}

#[test]
fn with_listed_intermediates_a_crl_of_an_unknown_issuer_is_refused_and_a_listed_or_anchor_issuer_is_not()
 {
    let path = Path::new("/x/crl.pem");
    let crls = [due(b"inter", Some(30 * 86_400))];
    let strict =
        |cas: &[&[u8]], listed: &[&[u8]]| check_cas_and_times(&crls, cas, Some(listed), NOW, path);
    // listed: no warning and no refusal; an anchor of the CA file: the same, whatever is listed
    assert!(strict(&[b"ca"], &[b"inter"]).unwrap().is_empty());
    assert!(strict(&[b"inter"], &[b"other"]).unwrap().is_empty());
    // neither: refused, in words, with the CRL's number and no name
    for (cas, listed) in [
        (&[&b"ca"[..]][..], &[&b"other"[..]][..]),
        (&[], &[]),
        (&[b"ca"], &[b"inte"]),
    ] {
        let err = strict(cas, listed).expect_err("refused").to_string();
        assert!(err.contains("(number 1) whose issuer matches no CA in the client CA file and no certificate in the client intermediates file"), "{err}");
        assert!(
            !err.contains("inter\u{0}") && !err.contains("other"),
            "{err}"
        );
    }
    // the whole name is compared, not a prefix
    assert!(strict(&[b"ca"], &[b"inter-and-more"]).is_err());
    // without the option the same CRL only warns (the behaviour of #1625 is unchanged)
    let warned = check_cas_and_times(&crls, &[b"ca"], None, NOW, path).unwrap();
    assert_eq!(warned, vec![(1, Notice::NoCa)]);
}

#[test]
fn the_warning_names_the_crl_by_number_and_never_by_subject() {
    let crls = [due(b"first", Some(30 * 86_400)), due(b"second", Some(-5))];
    let got = check(&crls, &[b"first", b"second"]).unwrap();
    assert_eq!(got, vec![(2, Notice::Expired)]);
    let path = Path::new("/x/crl.pem");
    for notice in [Notice::Expired, Notice::ExpiresSoon, Notice::NoCa] {
        let line = notice_line_at("warning", path, 2, 3, notice);
        assert!(line.contains("warning: CRL 2 of 3 "), "{line}");
        assert!(line.ends_with("(client CRL file /x/crl.pem)"), "{line}");
    }
    let no_ca = notice_line_at("warning", path, 1, 1, Notice::NoCa);
    assert!(
        no_ca.contains("matches no CA in the client CA file; it only applies to clients that present an intermediate CA with that name; if that is not intended it does nothing"),
        "{no_ca}"
    );
    assert!(!no_ca.contains("list the"), "{no_ca}");
    assert!(
        notice_line_at("warning", path, 1, 1, Notice::Expired)
            .contains("has passed its nextUpdate")
    );
    assert!(notice_line_at("warning", path, 1, 1, Notice::ExpiresSoon).contains("within 7 days"));
}

#[test]
fn a_crl_with_a_malformed_time_or_no_readable_issuer_is_refused() {
    let ca: &[&[u8]] = &[b"ca"];
    let bad = |this: Vec<u8>, next: Option<Vec<u8>>| {
        CertificateRevocationListDer::from(crl_with(b"ca", true, this, next, &[]))
    };
    let good = el(0x17, b"700101000000Z");
    for crl in [
        bad(good.clone(), Some(el(0x17, b"701301000000Z"))),
        bad(good.clone(), Some(el(0x17, b"700132000000Z"))),
        bad(good.clone(), Some(el(0x18, b"19700101000000.5Z"))),
        bad(good.clone(), Some(el(0x17, b"7001010000"))),
        bad(el(0x17, b"70010100000A"), None),
    ] {
        let err = check(&[crl], ca).unwrap_err().to_string();
        assert!(err.contains("not a valid time"), "{err}");
    }
    let err = check(&[CertificateRevocationListDer::from(vec![0x30, 0x00])], ca)
        .unwrap_err()
        .to_string();
    assert!(err.contains("issuer cannot be read"), "{err}");
}

#[test]
fn the_owner_is_this_user_or_root_and_nobody_else() {
    assert!(owner_ok(501, 501));
    assert!(owner_ok(0, 501));
    assert!(!owner_ok(502, 501));
    assert!(owner_ok(0, 0));
}

#[test]
fn only_the_revocation_errors_are_logged() {
    use rustls::CertificateError as C;
    let slot = |e: rustls::Error| classify(&e).map(|(s, _)| s);
    assert_eq!(slot(rustls::Error::InvalidCertificate(C::Revoked)), Some(0));
    assert_eq!(
        slot(rustls::Error::InvalidCertificate(C::ExpiredRevocationList)),
        Some(1)
    );
    assert_eq!(
        slot(rustls::Error::InvalidCertRevocationList(
            rustls::CertRevocationListError::BadSignature
        )),
        Some(2)
    );
    assert_eq!(
        slot(rustls::Error::InvalidCertificate(C::UnknownIssuer)),
        None
    );
    assert_eq!(slot(rustls::Error::NoCertificatesPresented), None);
}

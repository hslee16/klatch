//! Differential tests for the CRL file read (#1441). `tls_crl_legacy.rs` is a frozen copy of `read_crls_as`,
//! `check_cas_and_times` and `notice_line_at` from before the health refactor. The live functions must agree with it on
//! every file shape (symbolic link, directory, wrong mode, wrong owner, too large, empty, bad PEM, too many CRLs, two of
//! one issuer, missing or malformed times, expired, due soon, unknown issuer) under every stage, clock, CA list and
//! intermediates list below: nothing accepted that was refused, nothing refused that was accepted, the same error text.

use super::legacy;
use super::*;
use crate::der_tests::{crl_with, el};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

/// 2027-01-15 00:00:05 UTC.
const EDGE: i64 = 1_799_971_205;

fn pem_of(ders: &[Vec<u8>]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for der in ders {
        out.push_str("-----BEGIN X509 CRL-----\n");
        let mut body = String::new();
        for chunk in der.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
            for i in 0..4 {
                body.push(if i <= chunk.len() {
                    A[(n >> (18 - 6 * i) & 63) as usize] as char
                } else {
                    '='
                });
            }
        }
        for line in body.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(line).unwrap());
            out.push('\n');
        }
        out.push_str("-----END X509 CRL-----\n");
    }
    out
}

fn gt(s: &str) -> Vec<u8> {
    el(0x18, s.as_bytes())
}

fn crl(issuer: &[u8], next: Option<&str>) -> Vec<u8> {
    crl_with(issuer, true, gt("20270101000000Z"), next.map(gt), &[])
}

enum Spec {
    Bytes(Vec<u8>, u32),
    Symlink,
    Directory,
    Missing,
}

fn specs() -> Vec<(&'static str, Spec)> {
    let ok = |ders: &[Vec<u8>]| Spec::Bytes(pem_of(ders).into_bytes(), 0o644);
    let due = |t: &str| crl(b"ca", Some(t));
    let mut v = vec![
        ("valid", ok(&[due("20270115000005Z")])),
        (
            "valid-mode-600",
            Spec::Bytes(pem_of(&[due("20270115000005Z")]).into_bytes(), 0o600),
        ),
        (
            "group-writable",
            Spec::Bytes(pem_of(&[due("20270115000005Z")]).into_bytes(), 0o664),
        ),
        (
            "other-writable",
            Spec::Bytes(pem_of(&[due("20270115000005Z")]).into_bytes(), 0o646),
        ),
        ("expired-early", ok(&[due("20270114000005Z")])),
        ("soon", ok(&[due("20270110000005Z")])),
        (
            "two-issuers",
            ok(&[
                due("20270115000005Z"),
                crl(b"other", Some("20270116000005Z")),
            ]),
        ),
        (
            "three-issuers",
            ok(&[
                due("20270115000005Z"),
                crl(b"other", Some("20270116000005Z")),
                crl(b"third", Some("20270101000005Z")),
            ]),
        ),
        (
            "same-issuer-twice",
            ok(&[due("20270115000005Z"), due("20270116000005Z")]),
        ),
        ("no-next-update", ok(&[crl(b"ca", None)])),
        ("before-1970", ok(&[crl(b"ca", Some("19690101000000Z"))])),
        ("bad-time", ok(&[crl(b"ca", Some("2027011500000"))])),
        ("garbage-der", ok(&[vec![1, 2, 3, 4]])),
        (
            "good-then-garbage-der",
            ok(&[due("20270115000005Z"), vec![0x30, 0x03, 1, 2, 3]]),
        ),
        ("empty", Spec::Bytes(Vec::new(), 0o644)),
        ("whitespace", Spec::Bytes(b" \n\t\r\n ".to_vec(), 0o644)),
        ("text", Spec::Bytes(b"not a crl at all".to_vec(), 0o644)),
        (
            "bad-base64",
            Spec::Bytes(
                b"-----BEGIN X509 CRL-----\n!!!!\n-----END X509 CRL-----\n".to_vec(),
                0o644,
            ),
        ),
        (
            "wrong-pem-kind",
            Spec::Bytes(
                b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n".to_vec(),
                0o644,
            ),
        ),
        (
            "too-large",
            Spec::Bytes(vec![b' '; MAX_BYTES as usize + 1], 0o644),
        ),
        (
            "at-the-cap",
            Spec::Bytes(vec![b' '; MAX_BYTES as usize], 0o644),
        ),
        ("symlink", Spec::Symlink),
        ("directory", Spec::Directory),
        ("missing", Spec::Missing),
    ];
    // 16 CRLs of 16 issuers is the most that is taken; 17 is refused; and the same with a repeated issuer at the end
    let many = |n: usize| -> Vec<Vec<u8>> {
        (0..n)
            .map(|i| crl(format!("issuer-{i:02}").as_bytes(), Some("20270115000005Z")))
            .collect()
    };
    v.push(("sixteen", ok(&many(16))));
    v.push(("seventeen", ok(&many(17))));
    let mut dup = many(16);
    dup.push(many(1).remove(0));
    v.push(("seventeen-with-a-repeat", ok(&dup)));
    v
}

fn materialise(dir: &std::path::Path, name: &str, spec: &Spec) -> PathBuf {
    let path = dir.join(name);
    match spec {
        Spec::Bytes(bytes, mode) => {
            std::fs::write(&path, bytes).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(*mode)).unwrap();
        }
        Spec::Symlink => {
            let target = dir.join("symlink-target");
            std::fs::write(&target, pem_of(&[crl(b"ca", Some("20270115000005Z"))])).unwrap();
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::os::unix::fs::symlink(&target, &path).unwrap();
        }
        Spec::Directory => std::fs::create_dir(&path).unwrap(),
        Spec::Missing => {}
    }
    path
}

fn show(r: &legacy::Crls) -> String {
    match r {
        Ok((crls, earliest)) => format!(
            "ok {:?} {earliest:?}",
            crls.iter().map(|c| c.as_ref().to_vec()).collect::<Vec<_>>()
        ),
        Err(e) => format!("err {e}"),
    }
}

#[test]
fn the_file_read_agrees_with_the_frozen_original_on_every_shape_stage_clock_and_list() {
    let dir = std::env::temp_dir().join(format!("klatch-crl-diff-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let me = crate::tls::euid();
    let cas: [&[&[u8]]; 4] = [
        &[],
        &[b"ca"],
        &[b"ca", b"other"],
        &[b"issuer-00", b"issuer-05"],
    ];
    let listed: [Option<&[&[u8]]>; 4] = [
        None,
        Some(&[]),
        Some(&[b"other"]),
        Some(&[b"other", b"third"]),
    ];
    let nows = [
        EDGE - 8 * 86_400,
        EDGE - 6 * 86_400,
        EDGE - 3_600,
        EDGE - 1,
        EDGE,
        EDGE + 1,
        EDGE + 86_400,
    ];
    let stages = [
        Stage::Start,
        Stage::Reload { in_force_due: None },
        Stage::Reload {
            in_force_due: Some(EDGE - 100),
        },
        Stage::Reload {
            in_force_due: Some(EDGE + 10),
        },
        Stage::Reload {
            in_force_due: Some(EDGE + 10 * 86_400),
        },
    ];
    let mut compared = 0;
    let mut accepted = 0;
    let mut refused = 0;
    for (name, spec) in specs() {
        let path = materialise(&dir, name, &spec);
        // a stranger's euid refuses the file on its owner; root's euid would only matter for files owned by root
        for euid in [me, me.wrapping_add(1)] {
            // a 4 MiB file is read in full, so it gets a thin slice of the grid
            let big = name == "too-large" || name == "at-the-cap";
            for ca in cas.iter().take(if big { 1 } else { cas.len() }) {
                let ca = *ca;
                for inter in listed.iter().take(if big { 1 } else { listed.len() }) {
                    let inter = *inter;
                    for now in nows.iter().take(if big { 1 } else { nows.len() }) {
                        let now = *now;
                        for stage in stages.iter().take(if big { 2 } else { stages.len() }) {
                            let stage = *stage;
                            let (old, _) = legacy::read_crls_as(&path, ca, inter, now, stage, euid);
                            let new = read_crls_as(&path, ca, inter, now, stage, euid);
                            assert_eq!(
                                show(&new),
                                show(&old),
                                "{name} euid={euid} ca={ca:?} inter={inter:?} now={now} stage={stage:?}"
                            );
                            compared += 1;
                            if old.is_ok() {
                                accepted += 1
                            } else {
                                refused += 1
                            }
                        }
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    // the corpus has both kinds of answer in quantity, so a test that compared only refusals would be noticed
    assert!(compared > 20_000, "{compared}");
    assert!(
        accepted > 1_000 && refused > 10_000,
        "{accepted} accepted, {refused} refused"
    );
}

#[test]
fn the_per_crl_checks_agree_with_the_frozen_original_on_mixed_lists() {
    let path = Path::new("/x/crl.pem");
    let times = [
        Some("20270115000005Z"),
        Some("20270115000004Z"),
        Some("20270109000005Z"),
        Some("20270101000000Z"),
        Some("19690101000000Z"),
        Some("2027"),
        None,
    ];
    let issuers: [&[u8]; 3] = [b"ca", b"other", b"stranger"];
    let cas: [&[&[u8]]; 3] = [&[], &[b"ca"], &[b"ca", b"other"]];
    let listed: [Option<&[&[u8]]>; 3] = [None, Some(&[]), Some(&[b"other"])];
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng as usize
    };
    for _ in 0..3_000 {
        let n = 1 + next() % 4;
        let crls: Vec<CertificateRevocationListDer<'static>> = (0..n)
            .map(|_| {
                let der = if next() % 25 == 0 {
                    vec![0x30, 0x01, 0x00]
                } else {
                    crl(issuers[next() % 3], times[next() % times.len()])
                };
                CertificateRevocationListDer::from(der)
            })
            .collect();
        let ca = cas[next() % 3];
        let inter = listed[next() % 3];
        let now = EDGE - 9 * 86_400 + (next() % (10 * 86_400)) as i64;
        let old = legacy::check_cas_and_times(&crls, ca, inter, now, path);
        let new = check_cas_and_times(&crls, ca, inter, now, path);
        let text = |r: &Result<Vec<(usize, Notice)>>| match r {
            Ok(v) => format!("ok {v:?}"),
            Err(e) => format!("err {e}"),
        };
        assert_eq!(
            text(&new),
            text(&old),
            "now={now} ca={ca:?} inter={inter:?}"
        );
    }
}

#[test]
fn the_notice_lines_agree_with_the_frozen_original_for_every_kind_and_level() {
    let path = Path::new("/x/crl.pem");
    for notice in [Notice::Expired, Notice::ExpiresSoon, Notice::NoCa] {
        for level in ["warning", "ALERT"] {
            for (n, of) in [(1, 1), (2, 3), (16, 16)] {
                assert_eq!(
                    notice_line_at(level, path, n, of, notice),
                    legacy::notice_line_at(level, path, n, of, notice)
                );
            }
        }
    }
}

#[test]
fn the_lines_a_read_prints_are_the_original_lines() {
    let dir = std::env::temp_dir().join(format!("klatch-crl-lines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let me = crate::tls::euid();
    let ders = [
        crl(b"ca", Some("20270115000005Z")),
        crl(b"other", Some("20270109000005Z")),
        crl(b"stranger", Some("20270201000000Z")),
    ];
    let path = materialise(
        &dir,
        "mixed",
        &Spec::Bytes(pem_of(&ders).into_bytes(), 0o644),
    );
    let ca: &[&[u8]] = &[b"ca"];
    for now in [EDGE - 8 * 86_400, EDGE - 100, EDGE, EDGE + 1] {
        for stage in [
            Stage::Start,
            Stage::Reload { in_force_due: None },
            Stage::Reload {
                in_force_due: Some(EDGE - 1_000),
            },
        ] {
            let (old, old_lines) = legacy::read_crls_as(&path, ca, None, now, stage, me);
            let crls = old.as_ref().ok().map(|(c, _)| c.len());
            if let Some(of) = crls {
                let notices =
                    check_cas_and_times(&old.as_ref().unwrap().0, ca, None, now, &path).unwrap();
                assert_eq!(
                    notice_lines(stage, &notices, of, &path),
                    old_lines,
                    "now={now} stage={stage:?}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

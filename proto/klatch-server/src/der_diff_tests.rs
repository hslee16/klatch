//! Characterisation and differential tests for `der.rs` (#der-health). `der_legacy.rs` is a frozen copy of the parser as it
//! was before the health refactor. Every public function of the live parser must agree with it on a pinned table of
//! edge cases and on a few thousand deterministic generated and mutated inputs; a fingerprint of the legacy results over
//! that corpus is pinned too, so a change to the corpus or to the reference is noticed. A parser change must not accept
//! anything it refused, nor refuse anything it accepted, nor change which error it reports.

use crate::der as live;
use crate::der_legacy as old;
use crate::der_tests::{crl_with, el};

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

/// The result of every public entry point on `input`, as one string (so legacy and live compare exactly, errors included).
fn old_results(input: &[u8]) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}",
        old::tlv(input),
        old::issuer_of(input),
        old::next_update_of(input).map_err(|e| format!("{e:?}")),
        old::subject_of(input),
        old::subject_and_key_of(input)
    )
}

fn live_results(input: &[u8]) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}",
        live::tlv(input),
        live::issuer_of(input),
        live::next_update_of(input).map_err(|e| format!("{e:?}")),
        live::subject_of(input),
        live::subject_and_key_of(input)
    )
}

fn cert(subject: &[u8], version: bool, spki: bool) -> Vec<u8> {
    let alg = el(0x30, &el(0x06, &[0x2a]));
    let mut tbs = Vec::new();
    if version {
        tbs.extend(el(0xa0, &el(0x02, &[2])));
    }
    tbs.extend(el(0x02, &[0x2a]));
    tbs.extend(&alg);
    tbs.extend(el(0x30, b"issuer"));
    tbs.extend(el(
        0x30,
        &[el(0x17, b"700101000000Z"), el(0x17, b"700102000000Z")].concat(),
    ));
    tbs.extend(el(0x30, subject));
    if spki {
        tbs.extend(el(0x30, &[alg.clone(), el(0x03, &[0, 1, 2])].concat()));
    }
    let mut body = el(0x30, &tbs);
    body.extend(&alg);
    body.extend(el(0x03, &[0, 1]));
    el(0x30, &body)
}

fn seeds() -> Vec<Vec<u8>> {
    let ut = |t: &[u8]| el(0x17, t);
    let gt = |t: &[u8]| el(0x18, t);
    let mut out = vec![
        crl_with(
            b"CA",
            true,
            ut(b"700101000000Z"),
            Some(ut(b"700102000000Z")),
            &[],
        ),
        crl_with(
            b"CA",
            false,
            ut(b"491231235959Z"),
            Some(gt(b"20500101000000Z")),
            &[],
        ),
        crl_with(b"CA", true, ut(b"700101000000Z"), None, &[]),
        crl_with(b"CA", true, ut(b"700101000000Z"), None, &el(0x30, &[])),
        crl_with(b"CA", true, ut(b"700101000000Z"), None, &el(0xa0, &[])),
        crl_with(b"CA", true, ut(b"700101000000Z"), None, &[0xff, 1, 2]),
        crl_with(
            b"CA",
            true,
            ut(b"691231235959Z"),
            Some(ut(b"700102000000Z")),
            &[],
        ),
        crl_with(
            b"CA",
            true,
            ut(b"700101000000Z"),
            Some(ut(b"700230000000Z")),
            &[],
        ),
        crl_with(
            b"",
            false,
            gt(b"19691231235959Z"),
            Some(gt(b"20000229120000Z")),
            &[],
        ),
        crl_with(
            &vec![9u8; 300],
            true,
            ut(b"700101000000Z"),
            Some(ut(b"991231235959Z")),
            &[],
        ),
        cert(b"subject", true, true),
        cert(b"subject", false, true),
        cert(b"subject", true, false),
        cert(b"", true, true),
        cert(&vec![7u8; 300], false, true),
        vec![],
        vec![0x30],
        vec![0x30, 0x00],
        vec![0x30, 0x80, 0x00, 0x00],
        vec![0x1f, 0x01, 0x00],
    ];
    // every time string shape
    for t in [
        &b"700101000000Z"[..],
        b"700101000000z",
        b"7001010000Z",
        b"700101000000+",
        b"701301000000Z",
        b"700001000000Z",
        b"700230000000Z",
        b"700229000000Z",
        b"000229000000Z",
        b"000101240000Z",
        b"000101006000Z",
        b"000101000060Z",
        b"+00101000000Z",
        b"70010 000000Z",
        b"20000101000000Z",
        b"2000010100000Z0",
        b"19000229000000Z",
        b"21000229000000Z",
        b"24000229000000Z",
    ] {
        out.push(crl_with(b"CA", true, ut(t), Some(gt(t)), &[]));
        out.push(crl_with(b"CA", true, gt(t), Some(ut(t)), &[]));
    }
    out
}

fn length_forms() -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    for tag in [0x30u8, 0x02, 0x1f, 0x3f, 0xa0, 0x00, 0xff] {
        for len in [
            &[][..],
            &[0x00],
            &[0x7f],
            &[0x80],
            &[0x81],
            &[0x81, 0x00],
            &[0x81, 0x7f],
            &[0x81, 0x80],
            &[0x81, 0xff],
            &[0x82, 0x00, 0x80],
            &[0x82, 0x00, 0x7f],
            &[0x82, 0x01, 0x00],
            &[0x82, 0xff, 0xff],
            &[0x83, 0x00, 0x01, 0x00],
            &[0x83, 0x01, 0x00, 0x00],
            &[0x84, 0x00, 0x00, 0x00, 0x80],
            &[0x84, 0x01, 0x00, 0x00, 0x00],
            &[0x84, 0xff, 0xff, 0xff, 0xff],
            &[0x85, 0x01, 0x00, 0x00, 0x00, 0x00],
            &[0x88, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            &[0xff],
        ] {
            for body in [0usize, 1, 0x7f, 0x80, 0x100] {
                let mut b = vec![tag];
                b.extend_from_slice(len);
                b.extend(std::iter::repeat_n(0x55, body));
                v.push(b);
            }
        }
    }
    v
}

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut b = seed.to_vec();
    for _ in 0..1 + rng.below(3) {
        match rng.below(6) {
            0 if !b.is_empty() => {
                let i = rng.below(b.len());
                b[i] ^= 1 << rng.below(8);
            }
            1 if !b.is_empty() => {
                let i = rng.below(b.len());
                b[i] = rng.next() as u8;
            }
            2 if !b.is_empty() => {
                let n = rng.below(b.len());
                b.truncate(n);
            }
            3 => {
                let i = rng.below(b.len() + 1);
                b.insert(i, rng.next() as u8);
            }
            4 if !b.is_empty() => {
                let i = rng.below(b.len());
                b.remove(i);
            }
            _ => b.push(rng.next() as u8),
        }
    }
    b
}

fn corpus() -> Vec<Vec<u8>> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let seeds = seeds();
    let mut out = seeds.clone();
    out.extend(length_forms());
    // every cut of every seed
    for s in &seeds {
        for cut in 0..s.len() {
            out.push(s[..cut].to_vec());
        }
    }
    // every single-byte value at every position of the shorter seeds
    for s in seeds.iter().filter(|s| s.len() < 120) {
        for i in 0..s.len() {
            for v in [
                0x00, 0x01, 0x02, 0x17, 0x18, 0x30, 0x7f, 0x80, 0x81, 0x84, 0xa0, 0xff,
            ] {
                let mut m = s.clone();
                m[i] = v;
                out.push(m);
            }
        }
    }
    for _ in 0..6000 {
        let s = &seeds[rng.below(seeds.len())];
        out.push(mutate(&mut rng, s));
    }
    for _ in 0..1500 {
        let n = rng.below(40);
        out.push((0..n).map(|_| rng.next() as u8).collect());
    }
    out
}

#[test]
fn live_and_legacy_agree_on_the_whole_corpus() {
    let corpus = corpus();
    assert!(corpus.len() > 8000, "corpus too small: {}", corpus.len());
    for (i, input) in corpus.iter().enumerate() {
        assert_eq!(
            live_results(input),
            old_results(input),
            "input #{i}: {input:02x?}"
        );
    }
}

#[test]
fn live_and_legacy_agree_on_every_time_string() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let alphabet = b"0123456789Zz+- 9";
    for tag in [0x16u8, 0x17, 0x18, 0x19, 0x30] {
        for len in [0usize, 12, 13, 14, 15, 16] {
            for _ in 0..1500 {
                let body: Vec<u8> = (0..len)
                    .map(|i| {
                        if i + 1 == len && rng.below(4) != 0 {
                            b'Z'
                        } else {
                            alphabet[rng.below(alphabet.len())]
                        }
                    })
                    .collect();
                assert_eq!(
                    live::time_to_unix(tag, &body),
                    old::time_to_unix(tag, &body),
                    "tag {tag:#x} {:?}",
                    String::from_utf8_lossy(&body)
                );
            }
        }
    }
    // every valid-looking date over a range of years agrees, leap days and century rules included
    for year in (1900..2200).chain([2399, 2400, 9999]) {
        for (month, day) in [
            (1, 1),
            (2, 28),
            (2, 29),
            (2, 30),
            (4, 30),
            (4, 31),
            (12, 31),
            (12, 32),
        ] {
            let t = format!("{year:04}{month:02}{day:02}235959Z");
            assert_eq!(
                live::time_to_unix(0x18, t.as_bytes()),
                old::time_to_unix(0x18, t.as_bytes()),
                "{t}"
            );
        }
    }
}

#[test]
fn legacy_results_over_the_corpus_are_pinned() {
    // FNV-1a over the legacy results of the whole corpus, with counts of each outcome class, so the corpus and the
    // reference cannot drift unnoticed.
    let (mut h, mut some, mut ok) = (0xcbf2_9ce4_8422_2325u64, 0usize, 0usize);
    let corpus = corpus();
    for input in &corpus {
        for b in old_results(input).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        some += usize::from(old::issuer_of(input).is_some());
        ok += usize::from(old::next_update_of(input).is_ok());
    }
    assert_eq!(
        (corpus.len(), some, ok, h),
        (PINNED_LEN, PINNED_SOME, PINNED_OK, PINNED_HASH)
    );
}

// Generated by running the pre-refactor parser (see `legacy_results_over_the_corpus_are_pinned`).
const PINNED_LEN: usize = 46681;
const PINNED_SOME: usize = 27659;
const PINNED_OK: usize = 452;
const PINNED_HASH: u64 = 5129819171550591038;

#[test]
fn pinned_tlv_table() {
    use live::tlv;
    let t = |b: &[u8]| tlv(b).map(|(tag, c, r)| (tag, c.to_vec(), r.to_vec()));
    assert_eq!(t(&[]), None);
    assert_eq!(t(&[0x30]), None);
    assert_eq!(t(&[0x30, 0x00]), Some((0x30, vec![], vec![])));
    assert_eq!(
        t(&[0x30, 0x01, 0xaa, 0xbb]),
        Some((0x30, vec![0xaa], vec![0xbb]))
    );
    assert_eq!(t(&[0x1f, 0x00]), None, "high tag number");
    assert_eq!(t(&[0x3f, 0x00]), None, "high tag number, constructed");
    assert_eq!(t(&[0x30, 0x80]), None, "indefinite");
    assert_eq!(t(&[0x30, 0x81, 0x7f]), None, "non-minimal one byte form");
    assert_eq!(t(&[0x30, 0x81, 0x00]), None);
    assert_eq!(t(&[0x30, 0x82, 0x00, 0x80]), None, "leading zero");
    assert_eq!(t(&[0x30, 0x85, 1, 0, 0, 0, 0]), None, "five length bytes");
    assert_eq!(
        t(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]),
        None,
        "huge declared length"
    );
    assert_eq!(t(&[0x30, 0x82, 0x01]), None, "length bytes cut short");
    assert_eq!(t(&[0x30, 0x05, 1, 2]), None, "content cut short");
    let mut long = vec![0x04, 0x81, 0x80];
    long.extend([7u8; 0x80]);
    long.push(9);
    let (tag, c, r) = tlv(&long).unwrap();
    assert_eq!((tag, c.len(), r), (0x04, 0x80, &[9u8][..]));
    let mut long2 = vec![0x04, 0x83, 0x01, 0x00, 0x00];
    long2.extend(vec![1u8; 0x1_0000]);
    assert_eq!(
        tlv(&long2).map(|(_, c, r)| (c.len(), r.len())),
        Some((0x1_0000, 0))
    );
}

#[test]
fn pinned_error_variants() {
    use live::TimeError::*;
    let ut = |t: &[u8]| el(0x17, t);
    let good = ut(b"700101000000Z");
    let nu = |c: Vec<u8>| live::next_update_of(&c);
    assert_eq!(nu(vec![]), Err(Unreadable));
    assert_eq!(
        nu(crl_with(b"CA", true, ut(b"7001010000"), None, &[])),
        Err(Unreadable)
    );
    assert_eq!(
        nu(crl_with(b"CA", true, good.clone(), None, &[])),
        Err(MissingNextUpdate)
    );
    assert_eq!(
        nu(crl_with(b"CA", true, good.clone(), None, &el(0x30, &[]))),
        Err(MissingNextUpdate)
    );
    assert_eq!(
        nu(crl_with(b"CA", true, good.clone(), None, &el(0xa0, &[]))),
        Err(MissingNextUpdate)
    );
    assert_eq!(
        nu(crl_with(b"CA", true, good.clone(), None, &[0x02, 0x05])),
        Err(Unreadable)
    );
    assert_eq!(
        nu(crl_with(b"CA", true, good.clone(), None, &el(0x02, &[1]))),
        Err(Unreadable)
    );
    assert_eq!(
        nu(crl_with(
            b"CA",
            true,
            ut(b"691231235959Z"),
            Some(good.clone()),
            &[]
        )),
        Err(BeforeEpoch)
    );
    assert_eq!(
        nu(crl_with(
            b"CA",
            true,
            good.clone(),
            Some(el(0x18, b"19691231235959Z")),
            &[]
        )),
        Err(BeforeEpoch)
    );
    assert_eq!(
        nu(crl_with(
            b"CA",
            true,
            good.clone(),
            Some(ut(b"700102000000Z")),
            &[]
        )),
        Ok(86_400)
    );
    assert_eq!(
        nu(crl_with(b"CA", true, good, Some(ut(b"700230000000Z")), &[])),
        Err(Unreadable)
    );
}

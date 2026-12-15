//! The post-quantum signing watch in RELEASING.md cannot lose an upstream (#2836). The section "Post-quantum signing
//! watch" holds one table row per upstream (Sigstore and cosign, GitHub attestations, crates.io, npm, PyPI, Homebrew),
//! each with a source URL and the date it was read (YYYY-MM-DD, or the words "not verified" for a claim that could not
//! be checked), a review step to run at each release, and the adoption condition. A document test only.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn section() -> String {
    let doc = std::fs::read_to_string(root().join("RELEASING.md")).expect("RELEASING.md");
    let rest = doc
        .split("## Post-quantum signing watch")
        .nth(1)
        .expect("RELEASING.md needs a '## Post-quantum signing watch' section");
    rest.split("\n## ").next().unwrap().to_string()
}

fn has_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(10).any(|w| {
        w.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
    })
}

#[test]
fn every_upstream_has_a_row_with_a_source_url_and_a_date() {
    let sec = section();
    for upstream in [
        "Sigstore",
        "cosign",
        "GitHub attestations",
        "crates.io",
        "npm",
        "PyPI",
        "Homebrew",
    ] {
        let rows: Vec<&str> = sec
            .lines()
            .filter(|l| l.starts_with('|') && l.contains(upstream))
            .collect();
        assert!(!rows.is_empty(), "no table row names {upstream}");
        let row = rows[0];
        assert!(
            row.contains("https://"),
            "{upstream} row has no source URL: {row}"
        );
        assert!(
            has_date(row),
            "{upstream} row has no read date (YYYY-MM-DD): {row}"
        );
    }
}

#[test]
fn the_section_has_a_release_review_step_and_the_adoption_condition() {
    let sec = section();
    assert!(
        sec.contains("At each release"),
        "no per-release review step"
    );
    assert!(
        sec.contains("not verified"),
        "unverifiable claims must say 'not verified'"
    );
    for word in ["ML-DSA", "SLH-DSA", "first stable release", "dual"] {
        assert!(sec.contains(word), "adoption condition lacks '{word}'");
    }
    assert!(!sec.contains('\u{2014}'), "no em dashes");
}

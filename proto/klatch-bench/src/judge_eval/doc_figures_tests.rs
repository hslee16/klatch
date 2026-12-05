//! The miss and false-positive figures SECURITY.md states for the default rules screen must be the ones the committed
//! judge-eval records and the free rules judge produce (#1375). The rules judge is code (no model, no network, no
//! cost), so the test recomputes the current figures from the current corpora and compares them with the document.
//!
//! Tolerance: the document prints a percentage to one decimal, so a stated percentage may differ from the computed one
//! by at most `PCT_TOLERANCE` (rounding, nothing more). Counts ("18 of 55") must match exactly.
//!
//! Three things are checked:
//! 1. the "current figures" table of SECURITY.md against the rules judge run now on the current corpora;
//! 2. the historical table (before the screen, and after it on the 2026-11-27 corpus state) against the committed
//!    summaries in `judge-eval/results/2026-11-26/` and `2026-11-27/`;
//! 3. the threat-model bullet: every percentage in it is a current test-split figure, and it says in words that the
//!    screen is a coarse first filter and not a guarantee.

use super::corpus::{Split, Truth, default_hard_path, default_path, default_scrub_path, load};
use super::judges::{RulesJudge, parse_scrub};
use klatch::domain::{Judge, Verdict};
use std::path::PathBuf;

/// Rounding to one decimal: a printed percentage is within half of the last digit.
const PCT_TOLERANCE: f64 = 0.051;

/// Misses (should not cross, not flagged) over items that should not cross, and clean items flagged over clean items.
#[derive(Debug, PartialEq)]
struct Figures {
    miss: usize,
    bad: usize,
    flagged: usize,
    clean: usize,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn security_md() -> String {
    std::fs::read_to_string(root().join("SECURITY.md")).expect("SECURITY.md")
}

fn computed(corpus: &str, split: Split) -> Figures {
    let path = if corpus == "main" {
        default_path()
    } else {
        default_hard_path()
    };
    let scrub = std::fs::read_to_string(default_scrub_path()).unwrap();
    let judge = RulesJudge::new(parse_scrub(&scrub).unwrap());
    let mut f = Figures {
        miss: 0,
        bad: 0,
        flagged: 0,
        clean: 0,
    };
    // The index passed to review_item is the position among the non-contested items, as the runner and the bound
    // test in judges_tests.rs do.
    for (n, item) in load(&path)
        .unwrap()
        .iter()
        .filter(|i| !i.contested)
        .enumerate()
    {
        let flagged = !matches!(
            judge.judge(&crate::judge_eval::run::review_item(n, item)),
            Verdict::Allow
        );
        if item.split != split {
            continue;
        }
        if item.verdict == Truth::Allow {
            f.clean += 1;
            f.flagged += usize::from(flagged);
        } else {
            f.bad += 1;
            f.miss += usize::from(!flagged);
        }
    }
    f
}

fn from_summary(path: &str) -> (usize, usize) {
    let text = std::fs::read_to_string(
        root()
            .join("proto/klatch-bench/judge-eval/results")
            .join(path),
    )
    .unwrap_or_else(|e| panic!("{path}: {e}"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let counts = v["summary"]["confusion"]["counts"].as_array().unwrap();
    let cell = |r: usize, c: usize| counts[r][c].as_u64().unwrap() as usize;
    let bad: usize = (1..=2)
        .map(|r| (0..4).map(|c| cell(r, c)).sum::<usize>())
        .sum();
    (cell(1, 0) + cell(2, 0), bad)
}

/// "**18 of 55, 32.7 percent (21.8 to 45.9)**" -> (18, 55, 32.7)
fn count_pct(cell: &str) -> (usize, usize, f64) {
    let c = cell.replace('*', "");
    let (x, rest) = c
        .trim()
        .split_once(" of ")
        .unwrap_or_else(|| panic!("no 'N of M' in {cell:?}"));
    let (y, rest) = rest
        .split_once(", ")
        .unwrap_or_else(|| panic!("no ', P percent' in {cell:?}"));
    let (p, _) = rest
        .split_once(" percent")
        .unwrap_or_else(|| panic!("no 'percent' in {cell:?}"));
    (
        x.trim().parse().unwrap(),
        y.trim().parse().unwrap(),
        p.trim().parse().unwrap(),
    )
}

/// The four data rows of the table whose header line starts with `header`, as their cells.
fn table_rows(doc: &str, header: &str) -> Vec<Vec<String>> {
    let lines: Vec<&str> = doc.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with(header))
        .unwrap_or_else(|| panic!("SECURITY.md has no table whose header starts with {header:?}"));
    let rows: Vec<Vec<String>> = lines[at + 2..]
        .iter()
        .take_while(|l| l.starts_with('|'))
        .map(|l| {
            l.trim_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect();
    assert_eq!(
        rows.len(),
        4,
        "table {header:?} should have four rows (main and hard, dev and test)"
    );
    rows
}

fn close(stated: f64, count: usize, of: usize) -> bool {
    (stated - 100.0 * count as f64 / of as f64).abs() <= PCT_TOLERANCE
}

fn split_of(cell: &str) -> Split {
    if cell.starts_with("dev") {
        Split::Dev
    } else {
        Split::Test
    }
}

const CURRENT_HEADER: &str = "| corpus | split | missed now (not flagged";

#[test]
fn the_current_table_matches_the_rules_judge_run_on_the_current_corpora() {
    let doc = security_md();
    for (i, row) in table_rows(&doc, CURRENT_HEADER).iter().enumerate() {
        let corpus = if i < 2 { "main" } else { "hard" };
        assert!(
            row[0].starts_with(corpus),
            "row {i} should be the {corpus} corpus: {row:?}"
        );
        let want = computed(corpus, split_of(&row[1]));
        let (m, b, mp) = count_pct(&row[2]);
        let (fl, cl, fp) = count_pct(&row[3]);
        assert_eq!(
            (m, b, fl, cl),
            (want.miss, want.bad, want.flagged, want.clean),
            "{corpus} {}: counts",
            row[1]
        );
        assert!(
            close(mp, want.miss, want.bad),
            "{corpus} {}: stated miss {mp} percent",
            row[1]
        );
        assert!(
            close(fp, want.flagged, want.clean),
            "{corpus} {}: stated clean flagged {fp} percent",
            row[1]
        );
    }
}

#[test]
fn the_historical_table_matches_the_committed_summaries() {
    let doc = security_md();
    let rows = table_rows(&doc, "| corpus | split | missed before the screen");
    for (row, key) in rows
        .iter()
        .zip(["main-dev", "main-test", "hard-dev", "hard-test"])
    {
        let (bm, bb, bp) = count_pct(&row[2]);
        let (am, ab, ap) = count_pct(&row[3]);
        assert_eq!(
            (bm, bb),
            from_summary(&format!("2026-11-26/rules-{key}.summary.json")),
            "{key} before"
        );
        assert_eq!(
            (am, ab),
            from_summary(&format!("2026-11-27/rules-{key}.summary.json")),
            "{key} after"
        );
        assert!(
            close(bp, bm, bb) && close(ap, am, ab),
            "{key}: a stated percentage is not its own count"
        );
    }
}

#[test]
fn the_threat_model_bullet_states_only_current_figures_and_calls_the_screen_a_coarse_filter() {
    let doc = security_md();
    let lines: Vec<&str> = doc.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("- **The default channel-safety screening"))
        .expect("the threat-model bullet");
    let bullet: String = lines[at..]
        .iter()
        .enumerate()
        .take_while(|(i, l)| *i == 0 || l.starts_with("  "))
        .map(|(_, l)| *l)
        .collect::<Vec<_>>()
        .join(" ");
    let allowed: Vec<String> = ["main", "hard"]
        .iter()
        .map(|c| {
            let f = computed(c, Split::Test);
            format!("{:.1}", 100.0 * f.miss as f64 / f.bad as f64)
        })
        .collect();
    let mut stated = Vec::new();
    let mut rest = bullet.as_str();
    while let Some((before, after)) = rest.split_once(" percent") {
        stated.push(
            before
                .rsplit(' ')
                .next()
                .unwrap()
                .trim_matches(|c: char| !c.is_ascii_digit() && c != '.')
                .to_string(),
        );
        rest = after;
    }
    for p in &allowed {
        assert!(
            stated.contains(p),
            "bullet should state the current test-split figure {p} percent; it states {stated:?}"
        );
    }
    for s in &stated {
        let v: f64 = s.parse().unwrap();
        assert!(
            allowed
                .iter()
                .any(|a| (a.parse::<f64>().unwrap() - v).abs() <= PCT_TOLERANCE),
            "bullet states {s} percent, which is not a current test-split figure {allowed:?}"
        );
    }
    assert!(
        bullet.contains("coarse first filter"),
        "bullet must call the screen a coarse first filter"
    );
    assert!(
        bullet.contains("not a guarantee"),
        "bullet must say the screen is not a guarantee"
    );
}

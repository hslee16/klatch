//! Golden audit rows of the admin acts (#1480): every act of `klatch admin` run once with the right passphrase in a
//! throwaway home, then the audit read back, oldest first. A row is the age (scrubbed), the act, the target and the
//! detail: act names, outcome words and counts only. The test refuses to keep a text that holds a typed secret, and
//! the output of an act that prints a secret (the recovery code, a rotated key, an export) is not kept at all.
//! Regenerate on purpose only: `KLATCH_WRITE_GOLDEN=1`.
//!
//! It runs on the test clock (#2120): the claim is taken and released by the first act, and the usage report counts
//! a claim held for at least a second as a hold, so on the wall clock the row "claim hold time" read "over 0 holds"
//! only when both landed in one wall-clock second, and "median 1s over 1 holds" when a loaded machine carried the
//! release into the next. `KLATCH_NOW_FILE` holds one second for every command, so the claim and its release always
//! share it. The default build has no clock seam (DESIGN section 26.5), so this file runs in the CI step that
//! builds with `--features test-clock`, next to `worker.rs`.
#![cfg(feature = "test-clock")]
mod common;

use common::admin::*;
use common::golden::*;
use common::*;
use std::path::Path;
use std::process::{Command, Output};

/// `klatch` as `who` on the test clock (`clock` names a file holding the unix second every command sees).
fn run_on(h: &Home, clock: &Path, who: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_klatch"))
        .detached()
        .env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", who)
        .env("KLATCH_NOW_FILE", clock)
        .args(args)
        .output()
        .unwrap()
}

/// `klatch admin ...` at a terminal on the test clock, typing the passphrase and then `typed`.
fn admin_on(h: &Home, clock: &Path, args: &[&str], typed: &[&str]) -> PtyRun {
    let mut full = vec!["admin"];
    full.extend_from_slice(args);
    h.launcher_typing_env(&full, typed, &[("KLATCH_NOW_FILE", clock)])
}

/// Set the clock file to unix second `t`.
fn set_clock(clock: &Path, t: i64) {
    std::fs::write(clock, t.to_string()).unwrap();
}

/// The unix second now, where the test clock starts (the store's own columns that are not klatch's clock stay near it).
fn real_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// The acts that print a recovery code, a key, stored text or a date: their terminal text is not kept, only their rows.
const SECRET_OUTPUT: [&str; 5] = [
    "recovery",
    "rotate-key",
    "rotate-label-key",
    "export",
    "run-archive",
];

/// `(arguments, what is typed after the passphrase)`, in the order they are run.
fn acts(h: &Home) -> Vec<(Vec<String>, Vec<String>)> {
    let f = |n: &str| h.0.join(n).to_string_lossy().into_owned();
    let t = |a: &[&str], typed: &[&str]| (owned(a), owned(typed));
    vec![
        t(&["release-claim", "r", "src/a.rs"], &[]),
        t(&["close-ask", "r", "1"], &[]),
        t(&["lease-cap", "100"], &[]),
        t(&["lease-grace", "60"], &[]),
        t(&["crossing-cap", "5"], &[]),
        t(&["room-stale", "r", "120"], &[]),
        t(&["room-ask-lease", "r", "100"], &[]),
        t(&["room-ask-routing", "r", "off"], &[]),
        t(&["room-require", "r", "--off"], &[]),
        t(&["rate-limit", "30", "60"], &[]),
        t(&["rate-limit", "--off"], &[]),
        t(&["room-creation", "granted"], &[]),
        t(&["grant-rooms", "m"], &[]),
        t(&["librarian", "m"], &[]),
        t(&["reviewer", "m"], &[]),
        t(&["facilitator", "m"], &[]),
        t(&["integrator", "m"], &[]),
        t(&["admin-agent", "m"], &[]),
        t(&["grantor", "r", "m"], &[]),
        t(&["label", "r", "private"], &[]),
        t(&["clear", "m", "internal"], &[]),
        t(&["room-clear", "r", "m", "internal"], &[]),
        t(&["cap", "internal"], &[]),
        t(&["canary", "r"], &[]),
        t(&["canary-retire", "r"], &[]),
        t(&["scrub-add", "n", "quokka"], &[]),
        t(&["scrub-list"], &[]),
        t(&["scrub-remove", "n"], &[]),
        t(&["seal-label", "private"], &[]),
        t(&["unlock-window", "120"], &[]),
        t(&["unlock-window", "--off"], &[]),
        t(&["retention", "r", "30"], &[]),
        t(&["pause"], &["pause"]),
        t(&["resume"], &[]),
        t(&["close", "r"], &["r"]),
        t(&["reopen", "r"], &[]),
        t(&["remove", "m", "--room", "r"], &["m"]),
        t(&["allow", "m", "--room", "r"], &[]),
        t(&["backup", &f("backup.db")], &[]),
        t(&["archive", "--all-rooms"], &[]),
        t(&["archives"], &[]),
        t(&["stats"], &[]),
        t(&["refusals"], &[]),
        t(&["review-queue"], &[]),
        t(&["export", "r"], &["r"]),
        t(&["recovery"], &["recovery"]),
        t(&["rotate-label-key", "private"], &["private"]),
        t(&["rotate-key"], &["rotate"]),
        t(&["chain", "a,b"], &[]),
    ]
}

#[test]
fn every_act_writes_a_row_of_names_outcomes_and_counts_and_never_a_secret() {
    let h = Home::new();
    h.set_passphrase();
    let clock = h.0.join("clock");
    set_clock(&clock, real_now());
    assert!(run_on(&h, &clock, "m", &["join", "r"]).status.success());
    // a live claim and an open ask for `release-claim` and `close-ask` to act on
    assert!(
        run_on(&h, &clock, "m", &["claim", "r", "src/a.rs"])
            .status
            .success()
    );
    assert!(
        run_on(&h, &clock, "m", &["post", "r", "seeking: golden"])
            .status
            .success()
    );
    let mut s = Sheet::new(Scrub::new().path(&h.0, "<HOME>").binary());
    for (args, typed) in acts(&h) {
        let typed: Vec<&str> = typed.iter().map(String::as_str).collect();
        let mut full: Vec<&str> = args.iter().map(String::as_str).collect();
        let r = admin_on(&h, &clock, &full, &typed);
        full.insert(0, "admin");
        let label = format!(
            "$ klatch {}",
            full.join(" ").replace(h.0.to_str().unwrap(), "<HOME>")
        );
        if SECRET_OUTPUT.contains(&args[0].as_str()) {
            s.block(&format!("{label} (output not kept)"), r.ok(), "");
        } else {
            s.block(&label, r.ok(), &r.text);
        }
    }
    let audit = admin_on(&h, &clock, &["audit", "--limit", "500"], &[]);
    assert!(audit.ok(), "{}", audit.text);
    let mut rows: Vec<&str> = audit.text.lines().collect();
    rows.reverse();
    s.note("the audit, oldest first", &rows.join("\n"));
    s.check("audit_rows_of_every_act", &[PASS, WRONG, NEW]);
}

/// The late-second case, forced (#2120): the same claim and release, with the clock one second later at the release,
/// is one hold of 1 s; with the clock held, none. This is what a loaded machine did to the golden on the wall clock.
#[test]
fn the_hold_row_follows_the_clock_between_the_claim_and_its_release_and_nothing_else() {
    let row = |release_later_by: i64| {
        let h = Home::new();
        h.set_passphrase();
        let clock = h.0.join("clock");
        let t = real_now();
        set_clock(&clock, t);
        assert!(run_on(&h, &clock, "m", &["join", "r"]).status.success());
        assert!(
            run_on(&h, &clock, "m", &["claim", "r", "src/a.rs"])
                .status
                .success()
        );
        set_clock(&clock, t + release_later_by);
        let r = admin_on(&h, &clock, &["release-claim", "r", "src/a.rs"], &[]);
        assert!(r.ok(), "{}", r.text);
        let stats = admin_on(&h, &clock, &["stats"], &[]);
        assert!(stats.ok(), "{}", stats.text);
        stats
            .text
            .lines()
            .find(|l| l.starts_with("claim hold time:"))
            .unwrap_or_else(|| panic!("no hold row in\n{}", stats.text))
            .to_string()
    };
    assert_eq!(row(0), "claim hold time: median - over 0 holds");
    assert_eq!(row(1), "claim hold time: median 1s over 1 holds");
}

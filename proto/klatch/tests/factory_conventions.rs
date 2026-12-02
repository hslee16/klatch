//! The factory conventions of FACTORY.md (#2002, #2005, epic #2010): what a job closure handoff and a proof handoff may
//! carry, and how an opaque `fp:` or `ticket:` claim excludes a second worker. No new surface; these tests pin the
//! behaviour the convention text relies on.
mod common;
use common::*;

const GITHUB_TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

#[test]
fn a_job_closed_handoff_and_a_proof_handoff_are_read_back_by_a_late_joiner() {
    let h = Home::new();
    let closed = "{\"job\":\"ticket:2002\",\"outcome\":\"duplicate\",\"of\":\"ticket:1999\"}";
    let proof = "{\"commits\":[\"abc1234\"],\"cmd\":\"cargo test --lib\",\"before\":101,\"after\":0,\"ci\":\"run 4521\"}";
    h.ok(
        "w1",
        &[
            "post",
            "--kind",
            "proof",
            "--payload",
            proof,
            "r",
            "proof for 2002",
        ],
    );
    h.ok(
        "w1",
        &[
            "post",
            "--kind",
            "job.closed",
            "--payload",
            closed,
            "r",
            "closed 2002",
        ],
    );
    let late = h.ok("late", &["read", "r", "--peek"]);
    assert!(
        late.contains("[handoff proof") && late.contains("abc1234"),
        "{late}"
    );
    assert!(
        late.contains("[handoff job.closed") && late.contains("\"outcome\":\"duplicate\""),
        "{late}"
    );
}

#[test]
fn every_outcome_word_of_a_job_closed_handoff_is_accepted() {
    let h = Home::new();
    for word in ["pr", "duplicate", "already-fixed", "no-repro", "declined"] {
        let payload = format!("{{\"job\":\"ticket:7\",\"outcome\":\"{word}\"}}");
        h.ok(
            "w1",
            &[
                "post",
                "--kind",
                "job.closed",
                "--payload",
                &payload,
                "r",
                &format!("closed: {word}"),
            ],
        );
    }
    // the message body must differ from the previous one (a repeated body is refused), so put the outcome in it too
    let again = h.fail(
        "w1",
        &[
            "post",
            "--kind",
            "job.closed",
            "--payload",
            "{}",
            "r",
            "closed: declined",
        ],
    );
    assert!(again.contains("say something new"), "{again}");
    let all = h.ok("late", &["read", "r", "--peek"]);
    assert_eq!(all.matches("[handoff job.closed").count(), 5, "{all}");
}

#[test]
fn a_credential_in_a_closure_or_proof_payload_is_refused_and_not_stored() {
    let h = Home::new();
    for kind in ["job.closed", "proof"] {
        let payload = format!("{{\"note\":\"token {GITHUB_TOKEN}\"}}");
        let e = h.fail(
            "w1",
            &["post", "--kind", kind, "--payload", &payload, "r", "b"],
        );
        assert!(
            !e.contains(GITHUB_TOKEN),
            "the refusal repeated the credential: {e}"
        );
    }
    assert!(
        h.ok("late", &["read", "r", "--peek"]).is_empty(),
        "a refused handoff was stored"
    );
}

#[test]
fn a_payload_at_the_limit_is_accepted_and_one_byte_over_is_refused() {
    let h = Home::new();
    h.ok(
        "w1",
        &[
            "post",
            "--kind",
            "proof",
            "--payload",
            &"p".repeat(16384),
            "r",
            "b",
        ],
    );
    let e = h.fail(
        "w1",
        &[
            "post",
            "--kind",
            "proof",
            "--payload",
            &"p".repeat(16385),
            "r",
            "b",
        ],
    );
    assert!(e.contains("at most"), "{e}");
}

#[test]
fn a_fingerprint_claim_excludes_a_second_worker_in_the_same_scope() {
    let h = Home::new();
    for target in ["fp:3f9a1c", "ticket:2002"] {
        h.ok("w1", &["claim", "r", target, "--member-scope", "A"]);
        let e = h.fail("w2", &["claim", "r", target, "--member-scope", "A"]);
        assert!(
            e.contains(target) && e.contains("w1"),
            "the loser is not told what holds it: {e}"
        );
    }
}

#[test]
fn an_exclusive_fingerprint_claim_does_not_exclude_another_scope_but_a_shared_one_does() {
    let h = Home::new();
    h.ok("w1", &["claim", "r", "fp:aa", "--member-scope", "A"]);
    h.ok("w2", &["claim", "r", "fp:aa", "--member-scope", "B"]);
    h.ok(
        "w1",
        &["claim", "r", "fp:bb", "--member-scope", "A", "--shared"],
    );
    let e = h.fail("w2", &["claim", "r", "fp:bb", "--member-scope", "B"]);
    assert!(e.contains("fp:bb"), "{e}");
}

#[test]
fn a_fingerprint_claim_outlives_the_claiming_command_and_anchor_done_releases_it() {
    let h = Home::new();
    h.ok(
        "w1",
        &[
            "claim",
            "r",
            "fp:cc",
            "--anchor",
            "wo:9",
            "--member-scope",
            "A",
        ],
    );
    // the claiming process has exited; the lease stands
    assert!(h.ok("w2", &["claims", "r"]).contains("fp:cc"));
    h.fail("w2", &["claim", "r", "fp:cc", "--member-scope", "A"]);
    assert!(h.launcher(&["anchor", "done", "wo:9"]).status.success());
    h.ok("w2", &["claim", "r", "fp:cc", "--member-scope", "A"]);
}

#[test]
fn a_claim_is_a_lease_of_at_most_a_day() {
    let h = Home::new();
    h.ok("w1", &["claim", "r", "fp:dd", "--ttl", "86400"]);
    let e = h.fail("w1", &["claim", "r", "fp:ee", "--ttl", "86401"]);
    assert!(e.contains("86400"), "{e}");
}

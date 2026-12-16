//! `klatch doctor` warns while live worker credentials mix keyed (format 1) and keyless (format 2) bundles (#2853),
//! says nothing while they are all one form, and never prints a token or a key.
mod common;

use common::*;

fn issue(h: &Home, member: &str, keyless: bool) -> String {
    let bundle = h.0.join(format!("{member}.bundle"));
    let mut args = vec![
        "worker",
        "issue",
        member,
        "--clearance",
        "internal",
        // Under 24 hours of life, so the expiry warning, which names the members, is in every report (#2943). With
        // the default life it appears only once a second has passed since issue.
        "--max-life",
        "3600",
        "--out",
        bundle.to_str().unwrap(),
    ];
    if keyless {
        args.push("--keyless");
    }
    let out = h.launcher_typing_env(&args, &[], &[]);
    assert!(out.ok(), "issue failed: {}", out.text);
    std::fs::read_to_string(&bundle).unwrap()
}

fn doctor(h: &Home) -> String {
    let o = h.launcher_command(&["doctor"]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
}

/// The bundle-form lines: the mix warning and the "cannot be ruled out" line both say "keyed and keyless". "keyless"
/// alone also matches any line that names a member such as `w-keyless` (#2943).
fn form_lines(t: &str) -> Vec<&str> {
    t.lines()
        .filter(|l| l.contains("keyed and keyless") && !l.starts_with(' '))
        .collect()
}

#[test]
fn doctor_warns_of_a_mix_of_keyed_and_keyless_credentials_and_prints_no_secret() {
    let h = Home::new();
    let keyed = issue(&h, "w-keyed", false);
    let keyless = issue(&h, "w-keyless", true);
    let t = doctor(&h);
    assert!(t.contains("credentials ending within 24 hours:"), "{t}");
    let l = form_lines(&t);
    assert_eq!(l.len(), 1, "{t}");
    assert!(l[0].starts_with("warn"), "{t}");
    assert!(l[0].contains("keyed (holds the store key): w-keyed"), "{t}");
    assert!(l[0].contains("keyless: w-keyless"), "{t}");
    for bundle in [keyed, keyless] {
        for line in bundle.lines() {
            if line.starts_with("token ") || line.starts_with("store ") {
                let secret = line.split(' ').nth(1).unwrap();
                assert!(!t.contains(secret), "a secret reached the report: {t}");
            }
        }
    }
}

#[test]
fn doctor_says_nothing_of_bundle_forms_when_live_credentials_are_all_one_form() {
    for keyless in [false, true] {
        let h = Home::new();
        issue(&h, "w-1", keyless);
        issue(&h, "w-2", keyless);
        let t = doctor(&h);
        assert!(form_lines(&t).is_empty(), "keyless={keyless}: {t}");
    }
}

#[test]
fn doctor_counts_only_the_credential_that_stands_after_a_revoke_and_reissue() {
    let h = Home::new();
    issue(&h, "w-1", false);
    issue(&h, "w-2", true);
    assert!(h.launcher(&["worker", "revoke", "w-1"]).status.success());
    let t = doctor(&h);
    assert!(form_lines(&t).is_empty(), "a revoked one counted: {t}");
    std::fs::remove_file(h.0.join("w-1.bundle")).unwrap();
    issue(&h, "w-1", true);
    let t = doctor(&h);
    assert!(form_lines(&t).is_empty(), "an earlier form counted: {t}");
}

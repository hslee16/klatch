//! The documented way to hand on part of a long claim (#3051): the commands in INTEGRATION.md run as written, with no
//! claim primitive of their own.
mod common;

use common::*;

const DOC: &str = include_str!("../../../INTEGRATION.md");

/// `(member, words)` for each command of the section; a `# holder` or `# helper` line says who types what follows.
fn documented() -> Vec<(String, Vec<String>)> {
    let section = DOC
        .split("### Handing on part of a long claim (#3051)")
        .nth(1)
        .expect("INTEGRATION.md has no section on handing on part of a claim");
    let section = section.split("\n## ").next().unwrap_or_default();
    let mut member = String::new();
    let mut out = Vec::new();
    for line in section.lines().filter_map(|l| l.strip_prefix("    ")) {
        if let Some(who) = line.strip_prefix("# ") {
            member = who.to_string();
        } else if let Some(rest) = line.strip_prefix("klatch ") {
            out.push((member.clone(), words(rest)));
        }
    }
    out
}

/// The words of a command line; only double quotes group.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, part) in line.split('"').enumerate() {
        if i % 2 == 1 {
            out.push(part.to_string());
        } else {
            out.extend(part.split_whitespace().map(String::from));
        }
    }
    out
}

#[test]
fn a_holder_hands_on_part_of_a_claim_and_keeps_the_rest_held_throughout() {
    let h = Home::new();
    h.ok("holder", &["claim", "build", "src/report"]);
    h.fail("helper", &["claim", "build", "src/report/render.rs"]);

    let steps = documented();
    assert!(steps.len() >= 6, "{steps:?}");
    let mut ask = String::new();
    for (member, args) in &steps {
        let args: Vec<String> = args.iter().map(|a| a.replace('N', &ask)).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = h.ok(member, &args);
        if args[0] == "ask" {
            let digits = out.chars().skip_while(|c| !c.is_ascii_digit());
            ask = digits.take_while(char::is_ascii_digit).collect();
            assert!(!ask.is_empty(), "no ask number in {out}");
        }
        // the part the holder keeps is never free for another member
        h.fail("other", &["claim", "build", "src/report/parse.rs"]);
    }
    let claims = h.ok("viewer", &["claims", "build"]);
    assert!(claims.contains("src/report/parse.rs"), "{claims}");
    assert!(!claims.contains("src/report/render.rs"), "{claims}");
}

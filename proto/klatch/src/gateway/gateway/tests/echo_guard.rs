//! The guard against a raw echo of a caller's text in an error (#1768).
//!
//! It reads the source (not the types), so it is deliberately strict: in the scanned directories, every value that
//! reaches the text of an error must pass through `shown(..)`, or be a number or constant, or be listed in `ALLOWED`
//! with the reason it is safe. An entry is keyed by the file, the exact format string and the exact argument, so a
//! second raw echo of the same name in the same file, with another message, is not covered by it, and a site that was
//! fixed is never listed.
//!
//! What it reads: the source is tokenised (strings with a `;` or a `{` in them stay one token, comments are gone,
//! balanced parentheses are followed), `#[cfg(test)]` items are skipped as items (not the rest of the file), and the
//! error sinks are the constructors and helpers that make an error text: `Error::Invalid`, `NotFound`, `Backend`,
//! `Busy` and `Bad`, `fail_with`, `rpc_error`, `invalid`, `refused`, `Err(..)`, the `reason` of a `Refused` and the
//! fields of a `Conflict`; inside `domain/error.rs` every `format!` and `write!` is a sink. A message built before the
//! constructor (`let msg = format!(..)` that a sink later uses) is read as if it stood in the sink.
//!
//! The pieces: `lex` (the tokenizer), `tokens` (groups, pieces, test items), `items` (functions, parameters, lets),
//! `rules` (what is safe, format strings, the sink names), `sinks` (where error text is made in a file), `scan` (the
//! echoes of one file), `allowlist` (the safe sites and the files read) and `cases` (the self-test sources).

mod allowlist;
mod cases;
mod exempt;
mod followups;
mod holes;
mod holes_more;
mod items;
mod lex;
mod rules;
mod scan;
mod sinks;
mod tokens;

use allowlist::{
    SCANNED, allowed, allowed_entries, is_test_file, matches_entry, rel, scanned_sources,
    unlisted_and_stale_top_entries,
};
use lex::{Tok, tokenize};
use rules::Echo;
use scan::raw_echoes;
use std::path::Path;
use tokens::without_test_items;

#[test]
fn no_error_repeats_a_raw_caller_value() {
    let mut found = Vec::new();
    for (_, file, src) in scanned_sources() {
        found.extend(raw_echoes(&file, &src).into_iter().filter(|e| !allowed(e)));
    }
    let report: Vec<String> = found
        .iter()
        .map(|e| {
            format!(
                "{}\t{}\t{:?}\t{}\twhy",
                rel(&e.file),
                e.func,
                e.template,
                e.arg
            )
        })
        .collect();
    assert!(
        found.is_empty(),
        "text of a caller is formatted raw into an error; wrap it in `shown(..)`, or if it was validated before, add \
         the site to ALLOWED with the reason:\n{}",
        report.join("\n")
    );
}

#[test]
fn the_allowlist_holds_no_unused_entry_and_every_entry_has_a_reason() {
    let entries = allowed_entries();
    let echoes: Vec<Echo> = scanned_sources()
        .iter()
        .flat_map(|(_, file, src)| raw_echoes(file, src))
        .collect();
    let unused: Vec<_> = entries
        .iter()
        .filter(|a| !echoes.iter().any(|e| matches_entry(e, a)))
        .map(|a| (a[0], a[3]))
        .collect();
    assert!(
        unused.is_empty(),
        "entries that match no raw echo (remove them): {unused:?}"
    );
    for a in &entries {
        assert!(
            a[4].trim().len() > 5 && a[4] != "why",
            "an entry needs a reason: {a:?}"
        );
        assert!(!a[3].contains("shown("), "a fixed site is listed: {a:?}");
    }
}

fn echoes(src: &str) -> Vec<Echo> {
    raw_echoes("x/gateway/x.rs", src)
}

#[test]
fn the_scanner_flags_each_blind_spot_snippet() {
    for (what, src) in cases::FLAGGED {
        assert!(!echoes(src).is_empty(), "not flagged: {what}");
    }
    for (what, src, arg) in cases::FLAGGED_ARG {
        assert!(
            echoes(src).iter().any(|e| e.arg == *arg),
            "not flagged: {what}: {:?}",
            echoes(src)
        );
    }
    for (what, src) in cases::NOT_FLAGGED {
        assert!(echoes(src).is_empty(), "flagged: {what}: {:?}", echoes(src));
    }
    assert!(!raw_echoes("x/domain/error.rs", cases::DISPLAY).is_empty());
    assert!(!raw_echoes("x/domain/other.rs", cases::DISPLAY).is_empty());
}

#[test]
fn the_scanner_flags_each_hole_the_reviews_found() {
    for (what, src, arg) in holes::FLAGGED_ARG {
        let found = echoes(src);
        assert!(
            found.iter().any(|e| e.arg == *arg),
            "not flagged: {what}: {found:?}"
        );
    }
    for (what, src) in holes::SAFE {
        assert!(echoes(src).is_empty(), "flagged: {what}: {:?}", echoes(src));
    }
}

#[test]
fn the_scanner_flags_each_shape_the_review_of_1871_found() {
    let missed: Vec<&str> = holes_more::FLAGGED
        .iter()
        .filter(|(_, src)| echoes(src).is_empty())
        .map(|(what, _)| *what)
        .collect();
    assert!(missed.is_empty(), "not flagged: {missed:#?}");
    let wrong: Vec<&str> = holes_more::SAFE
        .iter()
        .filter(|(_, src)| !echoes(src).is_empty())
        .map(|(what, _)| *what)
        .collect();
    assert!(wrong.is_empty(), "flagged: {wrong:#?}");
}

#[test]
fn the_scanner_reads_the_followups_of_1903() {
    let missed: Vec<&str> = followups::FLAGGED
        .iter()
        .filter(|(_, src)| echoes(src).is_empty())
        .map(|(what, _)| *what)
        .collect();
    assert!(missed.is_empty(), "not flagged: {missed:#?}");
    let wrong: Vec<&str> = followups::SAFE
        .iter()
        .filter(|(_, src)| !echoes(src).is_empty())
        .map(|(what, _)| *what)
        .collect();
    assert!(wrong.is_empty(), "flagged: {wrong:#?}");
}

#[test]
fn the_print_macros_are_sinks_outside_the_cli_commands_and_the_log_macros_everywhere() {
    let print = "fn f(member: &str) { eprintln!(\"bad {member}\"); println!(\"bad {}\", member); }";
    let cli = "/home/u/klatch/proto/klatch/src/commands/x.rs";
    assert!(!raw_echoes("x/src/gateway/x.rs", print).is_empty());
    assert!(!raw_echoes("x/src/session/x.rs", print).is_empty());
    assert!(raw_echoes(cli, print).is_empty());
    assert!(raw_echoes("x/src/commands/deep/x.rs", print).is_empty());
    for m in ["print", "println", "eprint", "eprintln"] {
        let one = format!("fn f(member: &str) {{ {m}!(\"bad {{member}}\"); }}");
        assert!(raw_echoes(cli, &one).is_empty(), "{m} in a command");
        assert!(!raw_echoes("x/src/gateway/x.rs", &one).is_empty(), "{m}");
    }
    // a directory named commands that is not src/commands is no command, whatever the checkout path
    for other in [
        "/home/u/commands/klatch/proto/klatch/src/gateway/x.rs",
        "/home/u/commands/klatch/proto/klatch/src/commands_x/x.rs",
        "x/src/gateway/commands/x.rs",
        "x/src/gateway/my_commands/x.rs",
        "x/src/gateway/commands.rs",
        "x/commands/x.rs",
        "commands/x.rs",
        "/home/u/src/commands/klatch/proto/klatch/src/gateway/x.rs",
    ] {
        assert!(!raw_echoes(other, print).is_empty(), "{other}");
    }
    // a checkout under a directory named src or commands still finds src/commands
    for nested in [
        "/home/u/src/commands/klatch/proto/klatch/src/commands/x.rs",
        "/home/u/src/klatch/proto/klatch/src/commands/x.rs",
    ] {
        assert!(raw_echoes(nested, print).is_empty(), "{nested}");
    }
    let log = "fn f(member: &str) { tracing::warn!(\"bad {member}\"); }";
    assert!(!raw_echoes(cli, log).is_empty());
    // a helper that prints is a sink helper outside the CLI, and not in it
    let helper = "fn say(m: &str) { println!(\"{}\", m); }\nfn g(a: &str) { say(a.to_string()); }";
    assert!(!raw_echoes("x/src/gateway/x.rs", helper).is_empty());
    assert!(raw_echoes(cli, helper).is_empty());
}

#[test]
fn only_a_reference_to_static_str_is_a_static_parameter() {
    let statics = |src: &str| -> Vec<String> {
        let items = items::Items::read(&tokens::Code::read(src));
        items.fns.into_iter().flat_map(|f| f.statics).collect()
    };
    assert_eq!(statics("fn f(why: &'static str) {}"), ["why"]);
    assert_eq!(statics("fn f(mut why: &'static str) {}"), ["why"]);
    assert_eq!(
        statics("fn f((a, b): (&'static str, &str), c: &'static str) {}"),
        ["a", "c"]
    );
    for ty in [
        "static str",
        "&str",
        "&'static mut str",
        "&'a str",
        "'static str",
        "&'static",
        "str",
    ] {
        assert!(statics(&format!("fn f(why: {ty}) {{}}")).is_empty(), "{ty}");
    }
}

#[test]
fn every_conversion_method_and_text_type_alone_makes_a_value_text() {
    for m in rules::CONVERSIONS {
        let src = format!("fn f() {{ Err(Error::Invalid(name.{m}())) }}");
        assert!(!echoes(&src).is_empty(), "not flagged: .{m}()");
    }
    for t in rules::TEXT_TYPES {
        let src = format!("fn f() {{ Err(Error::Invalid({t}::from(name))) }}");
        assert!(!echoes(&src).is_empty(), "not flagged: {t}::from");
    }
}

#[test]
fn the_scanner_reads_malformed_and_cut_sources_without_a_panic() {
    for src in holes::NO_PANIC {
        let _ = echoes(src);
    }
    // a prefix of every scanned file, cut every few hundred characters (#1844)
    for (_, file, src) in scanned_sources() {
        for (n, (i, _)) in src.char_indices().enumerate() {
            if n % 397 == 0 {
                let _ = raw_echoes(&file, &src[..i]);
            }
        }
    }
}

#[test]
fn every_entry_under_src_is_scanned_or_listed_as_not_yet_scanned() {
    let (unlisted, stale) = unlisted_and_stale_top_entries();
    assert!(
        unlisted.is_empty(),
        "new entries under src the echo guard does not read; add them to SCANNED (or, with a reason, to \
         NOT_YET_SCANNED): {unlisted:?}"
    );
    assert!(
        stale.is_empty(),
        "listed as not scanned but gone or scanned: {stale:?}"
    );
}

#[test]
fn a_file_is_a_test_file_by_its_exact_name_only() {
    assert!(is_test_file(Path::new("x/tests.rs")));
    assert!(is_test_file(Path::new("x/rooms_tests.rs")));
    assert!(!is_test_file(Path::new("x/requests.rs")));
    assert!(!is_test_file(Path::new("x/contests.rs")));
}

#[test]
fn the_scanner_passes_what_is_safe() {
    for (what, src) in cases::SAFE {
        assert!(echoes(src).is_empty(), "flagged: {what}: {:?}", echoes(src));
    }
}

#[test]
fn a_throwaway_raw_echo_is_found_in_every_scanned_directory() {
    let mut reached = std::collections::BTreeSet::new();
    for (dir, file, src) in scanned_sources() {
        if reached.contains(&dir) {
            continue;
        }
        let unallowed = |src: &str| {
            raw_echoes(&file, src)
                .iter()
                .filter(|e| !allowed(e))
                .count()
        };
        let mutant = format!(
            "{src}\nfn throwaway(member: &str) -> Result<(), Error> {{ Err(Error::Invalid(format!(\"bad {{member}}\"))) }}\n"
        );
        assert_eq!(unallowed(&mutant), unallowed(&src) + 1, "{file}");
        reached.insert(dir);
    }
    assert_eq!(reached.len(), SCANNED.len() + 1, "{reached:?}");
}
#[test]
fn code_after_the_test_module_in_gateway_rs_is_still_read() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gateway/gateway.rs");
    let t = without_test_items(&tokenize(&std::fs::read_to_string(root).unwrap()));
    assert!(t.contains(&Tok::Id("check_ask_shape".into())));
}

#[test]
fn an_allowlist_entry_holds_for_its_own_site_only() {
    let entry = [
        "f.rs",
        "a",
        "\"template {x}\"",
        "x",
        "a reason that is long enough",
    ];
    let echo = |file: &str, func: &str, template: &str, arg: &str| Echo {
        file: file.into(),
        func: func.into(),
        template: template.into(),
        arg: arg.into(),
    };
    assert!(matches_entry(
        &echo("p/src/f.rs", "a", "template {x}", "x"),
        &entry
    ));
    // the same file, format string and argument in another function is a new site
    assert!(!matches_entry(
        &echo("p/src/f.rs", "b", "template {x}", "x"),
        &entry
    ));
    assert!(!matches_entry(
        &echo("p/src/g.rs", "a", "template {x}", "x"),
        &entry
    ));
    assert!(!matches_entry(
        &echo("p/src/f.rs", "a", "template {y}", "x"),
        &entry
    ));
    assert!(!matches_entry(
        &echo("p/src/f.rs", "a", "template {x}", "y"),
        &entry
    ));
    // and through the scanner: one raw echo in a function is not covered by an entry for another function
    let two = "fn a() { Err(Error::Invalid(format!(\"template {x}\"))) }\nfn b() { Err(Error::Invalid(format!(\"template {x}\"))) }";
    let found = raw_echoes("p/src/f.rs", two);
    assert_eq!(found.len(), 2);
    assert_eq!(found.iter().filter(|e| matches_entry(e, &entry)).count(), 1);
}

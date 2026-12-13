//! #1410: the identity evidence level of a member is shown by `who`, the board and the `who` wire answer, and read by
//! nothing else. Identity evidence (who is this session) stays strictly separate from admin authority (the passphrase,
//! #1271), so no admin act, launcher act, rule or refusal may name the level.
//!
//! One narrow exception (#2034, owner decision 2026-12-03): the board classifies a lobby `merged: #N` word as
//! confirmed or as a claim by whether its sender is `credentialed`. That is the display of a lobby word, not an admin
//! or launcher act, and it goes through the single function `is_credentialed` in the gateway's evidence overlay
//! (`gateway/gateway/kind.rs`). The files that may call it are listed in `MERGED_CONFIRMERS`; they never name the
//! level itself, so the first test below still holds for them, and the admin and launcher sources may not call it.
//! #1726 adds one file to the list, `board/feed.rs`: it asks the same function whether the member named `gh-watch` holds
//! a live credential before the board reads that member's feed-room lines (a PR opened, a PR merged) as GitHub's word.
//! That too is board display; nothing there grants a right, and the admin and launcher sources still may not call it.
//!
//! This reads the whole non-test code of klatch, klatch-server and klatch-bench (#2260) and fails when a file outside the
//! display and wire allowlist names `EvidenceLevel` or reads the level (`.evidence.word()`, `with_evidence`, a bare
//! `.evidence` field read). Only test items are dropped: `#[cfg(test)]` modules, `mod x;` declarations, functions and
//! `use` lines, and the files they declare, so code after a test item is still scanned and a file is never skipped for
//! its name. The grantor, reviewer, integrator and room-requirement sources count as authority code, as does all of
//! klatch-server. A later change that wants to gate on the level has to change this list on purpose.
//!
//! The same rule covers the harness shown for a member (#1561 item 2): the harness a registry record names is display
//! only, so only the files on `HARNESS_ALLOWED` may name it (`harness_shown`, the overlay, the record source), and no
//! admin, keys, roles, worker or run source may read it for authority.

use std::path::{Path, PathBuf};

/// Names that are the harness display and nothing else (a plain `harness` is used all over klatch for other things).
const HARNESS_TOKENS: &[&str] = &[
    "harness_shown",
    "with_harness_shown",
    "with_harness_records",
    "HarnessRecords",
    "FsHarnessRecords",
];

/// Files that may name the harness display, and why. Paths are relative to `src/`.
const HARNESS_ALLOWED: &[(&str, &str)] = &[
    ("domain/model.rs", "the MemberInfo field"),
    (
        "domain/board/members.rs",
        "who and board rendering, BoardMember field",
    ),
    (
        "gateway/gateway/kind.rs",
        "the one overlay that fills the harness",
    ),
    (
        "gateway/gateway/delivery_retry.rs",
        "picks which wake path the retry ladder tries from the harness row (#2769); a wrong word only changes which retry is tried, it grants nothing and refuses nothing",
    ),
    (
        "gateway/gateway/harness_shown.rs",
        "the record source trait and its builder",
    ),
    ("gateway/gateway.rs", "the source field and its re-export"),
    ("gateway/mod.rs", "re-exports"),
    (
        "gateway/harness_records.rs",
        "the real source: the registry records",
    ),
    (
        "gateway/gateway/board/members.rs",
        "copies the harness to the board member",
    ),
    ("session/methods.rs", "the who wire answer"),
    (
        "member/mod.rs",
        "builds the real source and gives it to the gateways",
    ),
    (
        "store/conformance/members.rs",
        "the store conformance builds a member with no harness",
    ),
    (
        "store/minimal_store.rs",
        "a store builds a member with no harness",
    ),
    (
        "store/sqlite/api/members.rs",
        "a store builds a member with no harness",
    ),
];

/// Files that may name the level, and why. Paths are relative to `src/`.
const ALLOWED: &[(&str, &str)] = &[
    ("domain/evidence.rs", "the type"),
    ("domain/mod.rs", "re-export"),
    ("domain/model.rs", "the MemberInfo field"),
    (
        "domain/board/members.rs",
        "who and board rendering, BoardMember field",
    ),
    (
        "gateway/gateway/kind.rs",
        "the one overlay that fills the level",
    ),
    (
        "gateway/gateway/board/members.rs",
        "copies the level to the board member",
    ),
    ("session/methods.rs", "the who wire answer"),
    ("client/records.rs", "the client Member record"),
    ("client/methods.rs", "the client who wrapper"),
    (
        "store/sqlite/api/members.rs",
        "a store builds a member with no evidence",
    ),
];

/// The only callers of `is_credentialed`, and why. Paths are relative to `src/`. This is the explicit, narrow allowance
/// of #2034: who may confirm a `merged:` word on the board. Nothing here grants a right; the word only ends a PR on
/// the board display instead of showing it as a claim.
const MERGED_CONFIRMERS: &[(&str, &str)] = &[
    (
        "gateway/gateway/kind.rs",
        "defines it, from the same overlay that fills the level",
    ),
    (
        "gateway/gateway/board/queue.rs",
        "queue: a credentialed member's merged: word shows the PR as merged (item 184)",
    ),
    (
        "gateway/gateway/board/prs.rs",
        "open PRs: a credentialed member's merged: word ends the PR (item 84)",
    ),
    (
        "gateway/gateway/board/feed.rs",
        "feed fold (#1726): a feed line states a GitHub fact on the board only from the member gh-watch while it holds a live credential; display only",
    ),
];

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// If a comment, string, raw string or char literal starts at `i`, the index just past it, and whether it is a comment.
fn skip_literal(b: &[u8], i: usize) -> Option<(usize, bool)> {
    let n = b.len();
    if i >= n {
        return None;
    }
    let rest = &b[i..];
    if rest.starts_with(b"//") {
        let end = b[i..].iter().position(|c| *c == b'\n').map_or(n, |p| i + p);
        return Some((end, true));
    }
    if rest.starts_with(b"/*") {
        let mut depth = 0usize;
        let mut j = i;
        while j < n {
            if b[j..].starts_with(b"/*") {
                depth += 1;
                j += 2;
            } else if b[j..].starts_with(b"*/") {
                depth -= 1;
                j += 2;
                if depth == 0 {
                    return Some((j, true));
                }
            } else {
                j += 1;
            }
        }
        return Some((n, true));
    }
    // raw string: r"..", r#".."#, br#".."#
    let raw_at = if rest.starts_with(b"br") {
        Some(i + 2)
    } else if rest.starts_with(b"r") {
        Some(i + 1)
    } else {
        None
    };
    if let Some(mut j) = raw_at {
        let ident_before = i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        let mut hashes = 0;
        while j < n && b[j] == b'#' {
            hashes += 1;
            j += 1;
        }
        if !ident_before && j < n && b[j] == b'"' {
            let mut close = vec![b'"'];
            close.extend(std::iter::repeat_n(b'#', hashes));
            let end = (j + 1..n)
                .find(|k| b[*k..].starts_with(&close))
                .map_or(n, |k| k + close.len());
            return Some((end, false));
        }
    }
    if b[i] == b'"' {
        let mut j = i + 1;
        while j < n {
            match b[j] {
                b'\\' => j += 2,
                b'"' => return Some((j + 1, false)),
                _ => j += 1,
            }
        }
        return Some((n, false));
    }
    if b[i] == b'\'' {
        // a char literal ('x', '\n', '{') or a lifetime ('a)
        if i + 1 < n && b[i + 1] == b'\\' {
            let end = (i + 2..n.min(i + 12))
                .find(|k| b[*k] == b'\'')
                .map_or(i + 1, |k| k + 1);
            return Some((end, false));
        }
        if let Some(k) = (i + 2..n.min(i + 6)).find(|k| b[*k] == b'\'') {
            // only a char literal when exactly one character sits between the quotes
            let between = std::str::from_utf8(&b[i + 1..k]);
            if between.is_ok_and(|s| s.chars().count() == 1) {
                return Some((k + 1, false));
            }
        }
    }
    None
}

/// The index of the `]` closing the attribute that starts at `i` (`#[`), brackets matched.
fn attribute_end(b: &[u8], i: usize) -> usize {
    let mut depth = 0usize;
    let mut j = i + 1;
    while j < b.len() {
        if let Some((end, _)) = skip_literal(b, j) {
            j = end;
            continue;
        }
        match b[j] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    b.len()
}

/// Is this attribute text a `cfg` that holds only in a test build (`#[cfg(test)]`, `#[cfg(all(test, ..))]`)?
fn is_test_cfg(attr: &str) -> bool {
    let squeezed: String = attr.chars().filter(|c| !c.is_whitespace()).collect();
    squeezed == "#[cfg(test)]"
        || squeezed.starts_with("#[cfg(all(test,")
        || squeezed == "#[cfg(all(test))]"
}

/// The index past whitespace, comments and further attributes from `i`.
fn skip_trivia_and_attributes(b: &[u8], mut i: usize) -> usize {
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if let Some((end, true)) = skip_literal(b, i) {
            i = end;
        } else if b[i..].starts_with(b"#[") {
            i = attribute_end(b, i);
        } else {
            return i;
        }
    }
}

/// The index just past the item that starts at `i`: its `;` at depth zero, or its brace body, matched.
fn item_end(b: &[u8], i: usize) -> usize {
    let mut depth = 0usize;
    let mut j = i;
    while j < b.len() {
        if let Some((end, _)) = skip_literal(b, j) {
            j = end;
            continue;
        }
        match b[j] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return j + 1;
                }
            }
            b';' if depth == 0 => return j + 1,
            _ => {}
        }
        j += 1;
    }
    b.len()
}

/// The non-test code of a source file, with every comment and every `#[cfg(test)]` item (a module body, a `mod x;`
/// line, a function, a `use`) blanked out, and the names of the `#[cfg(test)] mod x;` files it declares. Only the
/// tests are dropped, never the code that follows them. A file-level `#![cfg(test)]` drops the whole file.
fn non_test_code(text: &str) -> (String, Vec<String>) {
    let b = text.as_bytes();
    let mut out = b.to_vec();
    let mut declared = Vec::new();
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for c in &mut out[from..to] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    let mut i = 0;
    while i < b.len() {
        if let Some((end, is_comment)) = skip_literal(b, i) {
            if is_comment {
                blank(&mut out, i, end);
            }
            i = end;
        } else if b[i..].starts_with(b"#![") {
            let end = attribute_end(b, i + 1);
            if is_test_cfg(&text[i..end].replacen("#!", "#", 1)) {
                return (String::new(), Vec::new());
            }
            i = end;
        } else if b[i..].starts_with(b"#[") {
            let end = attribute_end(b, i);
            if is_test_cfg(&text[i..end]) {
                let item = skip_trivia_and_attributes(b, end);
                let item_end = item_end(b, item);
                let header = text[item..item_end].trim_start();
                let header = header.strip_prefix("pub ").unwrap_or(header);
                let header = header
                    .strip_prefix("pub(crate) ")
                    .unwrap_or(header)
                    .trim_start();
                if let Some(rest) = header
                    .strip_prefix("mod ")
                    .filter(|r| r.trim_end().ends_with(';'))
                {
                    // `#[path = "x_tests.rs"] mod tests;` names its file, relative to the declaring file's directory
                    let path = text[end..item].find("#[path").and_then(|at| {
                        let attr = &text[end + at..];
                        let open = attr.find('"')? + 1;
                        let close = attr[open..].find('"')? + open;
                        Some(format!("={}", &attr[open..close]))
                    });
                    declared.push(
                        path.unwrap_or_else(|| {
                            rest.trim().trim_end_matches(';').trim().to_string()
                        }),
                    );
                }
                blank(&mut out, i, item_end);
                i = item_end;
            } else {
                i = end;
            }
        } else {
            i += 1;
        }
    }
    (String::from_utf8(out).unwrap(), declared)
}

/// The module directory of a source file: where its `mod x;` children live.
fn module_dir(rel: &str) -> String {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let stem = name.strip_suffix(".rs").unwrap_or(name);
    match (stem, dir) {
        ("mod" | "lib" | "main", _) => dir.to_string(),
        (_, "") => stem.to_string(),
        _ => format!("{dir}/{stem}"),
    }
}

/// The production sources under `root` as (label, non-test code). `prefix` labels a crate other than klatch, so an
/// allowlist entry (relative to klatch's `src/`) can never match another crate's file. A file is left out only when a
/// `#[cfg(test)] mod x;` declares it (or a directory above it), or when it is `#![cfg(test)]`: never because of its name.
fn production_sources(root: &Path, prefix: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    rs_files(root, &mut files);
    files.sort();
    let mut parsed = Vec::new();
    let mut test_modules: Vec<String> = Vec::new();
    for file in &files {
        let rel = relative(root, file);
        let (code, declared) = non_test_code(&std::fs::read_to_string(file).unwrap());
        let dir = module_dir(&rel);
        for name in declared {
            if let Some(path) = name.strip_prefix('=') {
                let parent = rel.rsplit_once('/').map_or("", |(d, _)| d);
                let joined = if parent.is_empty() {
                    path.to_string()
                } else {
                    format!("{parent}/{path}")
                };
                test_modules.push(joined.strip_suffix(".rs").unwrap_or(&joined).to_string());
            } else {
                test_modules.push(if dir.is_empty() {
                    name
                } else {
                    format!("{dir}/{name}")
                });
            }
        }
        parsed.push((rel, code));
    }
    parsed
        .into_iter()
        .filter(|(rel, _)| {
            !test_modules
                .iter()
                .any(|m| *rel == format!("{m}.rs") || rel.starts_with(&format!("{m}/")))
        })
        .map(|(rel, code)| (format!("{prefix}{rel}"), code))
        .collect()
}

/// Does this non-test text name or read the evidence level?
fn names_the_level(text: &str) -> bool {
    // other code has "evidence" of its own (a session id, a peer); only the level's type, its word, its overlay and the
    // member field that carries it are the level
    names_the_level_by_name(text) || reads_the_evidence_field(text)
}

/// The level's type, its word and its overlay, without the bare field read.
fn names_the_level_by_name(text: &str) -> bool {
    text.contains("EvidenceLevel")
        || text.contains("evidence_level")
        || text.contains(".evidence.word()")
        || text.contains("with_evidence")
}

/// A read of the `evidence` field of a member (`m.evidence`, `member.evidence == ..`), whatever the binding is called.
fn reads_the_evidence_field(text: &str) -> bool {
    text.match_indices(".evidence").any(|(at, _)| {
        !text[at + ".evidence".len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// Files with an `evidence` field of another type, and why. Paths are relative to klatch's `src/`. The member's level is
/// still caught in these by its type name, its word and its overlay; only the bare field read is not.
const OTHER_EVIDENCE: &[(&str, &str)] = &[
    (
        "member/identity.rs",
        "PeerEvidence: how a peer was identified",
    ),
    (
        "harness/probe.rs",
        "the liveness probe's own Evidence struct",
    ),
    ("harness/selftest.rs", "reads the probe's Evidence"),
    (
        "gateway/sys_lease.rs",
        "reads the probe's Evidence (quiet_for_ms)",
    ),
    (
        "session/mod.rs",
        "the connection's PeerEvidence handed to the identity resolver",
    ),
];

/// The production files under `root` outside `allowed` whose non-test code satisfies `hit(label, code)`.
fn level_offenders(
    root: &Path,
    prefix: &str,
    allowed: &[(&str, &str)],
    hit: &dyn Fn(&str, &str) -> bool,
) -> Vec<String> {
    production_sources(root, prefix)
        .into_iter()
        .filter(|(rel, code)| !allowed.iter().any(|(a, _)| a == rel) && hit(rel, code))
        .map(|(rel, _)| rel)
        .collect()
}

/// `level_offenders` over every scanned crate.
fn offenders_outside(allowed: &[(&str, &str)], hit: &dyn Fn(&str, &str) -> bool) -> Vec<String> {
    let mut offenders = Vec::new();
    for (prefix, root) in scan_roots() {
        offenders.extend(level_offenders(&root, prefix, allowed, hit));
    }
    offenders
}

/// The level guard's test on one file: the bare field read is excused only in a file with another `evidence` field.
fn level_hit(rel: &str, code: &str) -> bool {
    if OTHER_EVIDENCE.iter().any(|(f, _)| *f == rel) {
        names_the_level_by_name(code)
    } else {
        names_the_level(code)
    }
}

/// Every source tree whose non-test code is scanned: (label prefix, root).
fn scan_roots() -> Vec<(&'static str, PathBuf)> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    vec![
        ("", manifest.join("src")),
        ("klatch-server/", manifest.join("../klatch-server/src")),
        ("klatch-bench/", manifest.join("../klatch-bench/src")),
    ]
}

/// A scratch source tree for a planted violation.
fn plant(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("evidence-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root
}

#[test]
fn a_planted_read_after_a_cfg_test_item_is_caught() {
    // the grantor.rs shape: a `#[cfg(test)]` item early in the file, production authority code after it
    let root = plant(
        "after-cfg-test",
        &[(
            "gateway/grantor.rs",
            "#[cfg(test)]\nuse crate::fixtures::x;\n\npub fn grant(m: &Member) -> bool {\n    m.level == EvidenceLevel::Credentialed\n}\n",
        )],
    );
    assert_eq!(
        level_offenders(&root, "", &[], &level_hit),
        ["gateway/grantor.rs"]
    );
}

#[test]
fn a_planted_read_in_a_file_with_test_in_its_name_is_caught() {
    let root = plant(
        "test-in-name",
        &[(
            "attestation.rs",
            "pub fn ok(l: EvidenceLevel) -> bool { true }\n",
        )],
    );
    assert_eq!(
        level_offenders(&root, "", &[], &level_hit),
        ["attestation.rs"]
    );
}

#[test]
fn a_read_inside_a_cfg_test_module_is_still_allowed() {
    let root = plant(
        "in-test-mod",
        &[(
            "a.rs",
            "pub fn f() {}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    fn t() { let _ = EvidenceLevel::default(); }\n}\n",
        )],
    );
    assert!(level_offenders(&root, "", &[], &level_hit).is_empty());
}

#[test]
fn only_test_items_are_dropped_and_the_code_after_them_is_kept() {
    let text = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn s() { let _ = \"}\"; let _ = '}'; }\n}\nfn after_mod() {}\n\
                #[cfg(all(test, unix))]\nfn helper() { { } }\nfn after_fn() {}\n\
                #[cfg(test)]\n#[allow(dead_code)]\nuse x::{y, z};\nfn after_use() {}\n\
                #[cfg(not(test))]\nfn production_only() {}\n// EvidenceLevel in a comment\nfn last() {}\n";
    let (code, declared) = non_test_code(text);
    for kept in [
        "fn a()",
        "after_mod",
        "after_fn",
        "after_use",
        "production_only",
        "fn last",
    ] {
        assert!(code.contains(kept), "{kept} was dropped: {code}");
    }
    for dropped in ["mod tests", "fn s()", "helper", "x::", "EvidenceLevel"] {
        assert!(!code.contains(dropped), "{dropped} was kept: {code}");
    }
    assert!(declared.is_empty());
}

#[test]
fn a_cfg_test_mod_declaration_drops_its_line_only_and_names_the_file() {
    let text = "#[cfg(test)]\nmod stale_tests;\npub fn after() { EvidenceLevel::default(); }\n";
    let (code, declared) = non_test_code(text);
    assert_eq!(declared, ["stale_tests"]);
    assert!(code.contains("EvidenceLevel"));
    assert!(!code.contains("stale_tests"));
    assert!(
        non_test_code("#![cfg(test)]\nfn x() { EvidenceLevel::default(); }\n")
            .0
            .is_empty()
    );
}

#[test]
fn a_declared_test_file_is_left_out_and_a_file_with_test_in_its_name_is_not() {
    let root = plant(
        "declared",
        &[
            (
                "lib.rs",
                "#[cfg(test)]\nmod checks;\n#[cfg(test)]\nmod deep;\n",
            ),
            ("checks.rs", "fn t() { EvidenceLevel::default(); }\n"),
            ("deep/mod.rs", "mod inner;\n"),
            ("deep/inner.rs", "fn t() { EvidenceLevel::default(); }\n"),
            ("latest.rs", "fn live() { EvidenceLevel::default(); }\n"),
        ],
    );
    assert_eq!(level_offenders(&root, "", &[], &level_hit), ["latest.rs"]);
}

#[test]
fn a_path_attribute_names_the_test_file_it_declares() {
    let root = plant(
        "path-attr",
        &[
            (
                "domain/summary.rs",
                "#[cfg(test)]\n#[path = \"summary_tests.rs\"]\nmod tests;\n",
            ),
            (
                "domain/summary_tests.rs",
                "fn t() { EvidenceLevel::default(); }\n",
            ),
        ],
    );
    assert!(level_offenders(&root, "", &[], &level_hit).is_empty());
}

#[test]
fn the_other_evidence_list_names_only_files_that_exist_and_none_of_authority() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (rel, _) in OTHER_EVIDENCE {
        assert!(src.join(rel).is_file(), "{rel} is on the list but missing");
        assert!(!admin_or_launcher(rel), "{rel} is authority code");
    }
}

#[test]
fn the_scan_covers_the_server_and_the_bench() {
    let prefixes: Vec<_> = scan_roots().iter().map(|(p, _)| *p).collect();
    for want in ["klatch-server/", "klatch-bench/"] {
        assert!(prefixes.contains(&want), "{want} is not scanned");
    }
}

#[test]
fn a_planted_read_in_another_crate_is_caught() {
    let root = plant(
        "other-crate",
        &[(
            "tls_admit.rs",
            "fn admit(m: &M) -> bool { m.evidence.word() == \"credentialed\" }\n",
        )],
    );
    assert_eq!(
        level_offenders(&root, "klatch-server/", ALLOWED, &level_hit),
        ["klatch-server/tls_admit.rs"]
    );
}

#[test]
fn a_planted_field_read_without_the_type_name_is_caught() {
    let root = plant(
        "field-read",
        &[(
            "review.rs",
            "fn pick(m: &MemberInfo) -> bool { m.evidence == other }\n",
        )],
    );
    assert_eq!(level_offenders(&root, "", &[], &level_hit), ["review.rs"]);
}

#[test]
fn the_grantor_and_the_reviewer_are_authority_code() {
    for rel in [
        "gateway/gateway/grantor.rs",
        "gateway/gateway/grantor_legacy.rs",
        "gateway/gateway/reviewer.rs",
        "gateway/gateway/reviewer_legacy.rs",
        "gateway/gateway/integrator.rs",
        "gateway/gateway/room_require.rs",
        "klatch-server/tls_admit.rs",
    ] {
        assert!(admin_or_launcher(rel), "{rel} is not treated as authority");
    }
}

#[test]
fn nothing_but_the_display_and_the_wire_names_the_evidence_level() {
    let offenders = offenders_outside(ALLOWED, &level_hit);
    assert!(
        offenders.is_empty(),
        "these files name the evidence level but are not on the display allowlist (identity evidence must stay \
         separate from admin authority, #1410): {offenders:?}"
    );
}

/// Every source file of every scanned crate, test code included, as (label, text).
fn all_sources() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (prefix, root) in scan_roots() {
        let mut files = Vec::new();
        rs_files(&root, &mut files);
        for file in files {
            out.push((
                format!("{prefix}{}", relative(&root, &file)),
                std::fs::read_to_string(&file).unwrap(),
            ));
        }
    }
    out
}

#[test]
fn the_admin_and_launcher_sources_never_name_the_level() {
    for (rel, text) in all_sources() {
        if !admin_or_launcher(&rel) {
            continue;
        }
        assert!(
            !text.contains("EvidenceLevel") && !text.to_lowercase().contains("evidence_level"),
            "{rel} names the evidence level"
        );
    }
}

fn relative(src: &Path, file: &Path) -> String {
    file.strip_prefix(src)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn only_the_board_merged_word_readers_call_is_credentialed() {
    let mut offenders = Vec::new();
    let mut seen = Vec::new();
    for (prefix, root) in scan_roots() {
        for (rel, code) in production_sources(&root, prefix) {
            if !code.contains("is_credentialed") {
                continue;
            }
            seen.push(rel.clone());
            if !MERGED_CONFIRMERS.iter().any(|(allowed, _)| *allowed == rel) {
                offenders.push(rel);
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "these files read the credentialed level but are not the board's merged-word readers (#2034): {offenders:?}"
    );
    // the allowance is used as listed: a stale entry would be a loophole waiting to be filled
    for (allowed, _) in MERGED_CONFIRMERS {
        assert!(
            seen.iter().any(|s| s == allowed),
            "{allowed} is on the merged-word allowance but does not call is_credentialed"
        );
    }
}

#[test]
fn the_admin_and_launcher_sources_never_call_is_credentialed() {
    for (rel, text) in all_sources() {
        if admin_or_launcher(&rel) {
            assert!(
                !text.contains("is_credentialed"),
                "{rel} reads the credentialed level"
            );
        }
    }
}

/// Where authority lives: the admin acts, keys, roles, the worker launcher and the run source, and the code that grants,
/// reviews, integrates or requires (the grantor, the reviewer, the integrator, room requirements), and the whole of
/// `klatch-server`, which admits peers. `rel` is relative to klatch's `src/`, or starts with a crate label.
fn admin_or_launcher(rel: &str) -> bool {
    rel.starts_with("admin/")
        || rel.starts_with("keys/")
        || rel.starts_with("roles")
        || rel == "worker.rs"
        || rel == "run.rs"
        || rel.starts_with("gateway/gateway/workers")
        || rel.starts_with("gateway/gateway/roles")
        || rel.starts_with("gateway/gateway/admin")
        || rel.starts_with("gateway/gateway/grantor")
        || rel.starts_with("gateway/gateway/reviewer")
        || rel.starts_with("gateway/gateway/integrator")
        || rel.starts_with("gateway/gateway/room_require")
        || rel.starts_with("klatch-server/")
}

fn names_the_harness_display(text: &str) -> bool {
    HARNESS_TOKENS.iter().any(|t| text.contains(t))
}

#[test]
fn nothing_but_the_display_and_the_wire_names_the_harness_shown() {
    let offenders = offenders_outside(HARNESS_ALLOWED, &|_, code| names_the_harness_display(code));
    assert!(
        offenders.is_empty(),
        "these files name the harness display but are not on its allowlist (the harness a record names is display \
         only and grants nothing, #1561): {offenders:?}"
    );
}

#[test]
fn the_admin_and_launcher_sources_never_name_the_harness_display() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    for file in files {
        let rel = relative(&src, &file);
        if !admin_or_launcher(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !names_the_harness_display(&text),
            "{rel} names the harness display"
        );
    }
}

#[test]
fn the_harness_allowlist_names_only_files_that_exist_and_none_of_authority() {
    // a stale entry would quietly widen the list; an authority file on it would defeat the rule
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (rel, _) in HARNESS_ALLOWED {
        assert!(src.join(rel).is_file(), "{rel} is on the list but missing");
        assert!(!admin_or_launcher(rel), "{rel} is authority code");
    }
}

// #880: the harness a launcher DECLARES for a local worker. It is the launcher's word, not evidence and not the registry
// harness above, and it is display only. Two kinds of name, two lists:
// - the READ names (the member field, the overlay, the reader): only the display, wire and wiring files on
//   `DECLARED_READERS` may name them, and no authority source may, the issuing side included;
// - the WRITE names (the vocabulary type, the policy key the issue writes, the audit word): only the files on
//   `DECLARED_WRITERS`. The issuing side (`worker.rs`, `gateway/gateway/workers.rs`) is the one authority file that may
//   name the write names, because it is where the human's declaration is recorded; it may not read the declaration
//   back (checked below), and it names no read name.

/// Names that read or carry the declaration to a display.
const DECLARED_READ_TOKENS: &[&str] = &[
    "declared_harness",
    "with_declared_harness",
    "declared_harness_of",
];

/// Names that define or record the declaration.
const DECLARED_WRITE_TOKENS: &[&str] = &[
    "DeclaredHarness",
    "DECLARED_HARNESS_PREFIX",
    "declared-harness",
];

/// Files that may name the read names, and why. Paths are relative to `src/`.
const DECLARED_READERS: &[(&str, &str)] = &[
    ("domain/model.rs", "the MemberInfo field"),
    ("domain/mod.rs", "the module declaration"),
    (
        "domain/board/members.rs",
        "who and board rendering, BoardMember field",
    ),
    (
        "gateway/gateway/kind.rs",
        "the one overlay that fills it, from the policy row, for a live credential only",
    ),
    (
        "gateway/gateway/delivery_retry.rs",
        "falls back to the declared harness to pick which wake path the retry ladder tries (#2769); never authority",
    ),
    (
        "gateway/gateway/board/members.rs",
        "calls the overlay and copies the word to the board member",
    ),
    ("session/methods.rs", "the who wire answer"),
    ("client/records.rs", "the client Member record"),
    ("client/methods.rs", "the client who wrapper"),
    (
        "store/minimal_store.rs",
        "a store builds a member with no declaration",
    ),
    (
        "store/conformance/members.rs",
        "the store conformance builds a member with no declaration",
    ),
    (
        "store/sqlite/api/members.rs",
        "a store builds a member with no declaration",
    ),
];

/// Files that may name the write names, and why. Paths are relative to `src/`.
const DECLARED_WRITERS: &[(&str, &str)] = &[
    ("domain/declared_harness.rs", "the closed vocabulary"),
    ("domain/mod.rs", "re-export"),
    (
        "gateway/gateway/workers.rs",
        "the issue records the human's declaration with the credential",
    ),
    (
        "worker.rs",
        "`klatch worker issue --harness`: the human's declaration",
    ),
    (
        "gateway/gateway/kind.rs",
        "the overlay parses the stored word against the vocabulary",
    ),
];

/// The issuing side: the only authority files that may name the write names (never the read names).
const DECLARED_ISSUERS: &[&str] = &["worker.rs", "gateway/gateway/workers.rs"];

fn names_any(text: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|t| text.contains(t))
}

#[test]
fn nothing_but_the_display_and_the_wire_names_the_declared_harness() {
    let offenders = offenders_outside(DECLARED_READERS, &|_, code| {
        names_any(code, DECLARED_READ_TOKENS)
    });
    assert!(
        offenders.is_empty(),
        "these files name the declared harness but are not on its display allowlist (it is the launcher's word, \
         display only, and grants nothing, #880): {offenders:?}"
    );
}

#[test]
fn only_the_vocabulary_and_the_issuing_side_name_how_it_is_written() {
    let offenders = offenders_outside(DECLARED_WRITERS, &|_, code| {
        names_any(code, DECLARED_WRITE_TOKENS)
    });
    assert!(
        offenders.is_empty(),
        "these files name how the declared harness is recorded but are not on the writer list (#880): {offenders:?}"
    );
}

#[test]
fn no_authority_source_reads_the_declared_harness_and_only_the_issuer_names_the_write_side() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &mut files);
    for file in files {
        let rel = relative(&src, &file);
        if !admin_or_launcher(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !names_any(&text, DECLARED_READ_TOKENS),
            "{rel} names the declared harness a display reads"
        );
        if DECLARED_ISSUERS.contains(&rel.as_str()) {
            // the issuing side records the declaration and never reads it back
            for read in [".policy_get(", ".policy_list(", "harness_shown"] {
                assert!(
                    !non_test_code(&text).0.contains(read),
                    "{rel} (the issuer) reads state with {read}"
                );
            }
        } else {
            assert!(
                !names_any(&text, DECLARED_WRITE_TOKENS),
                "{rel} is authority code and names the declared harness"
            );
        }
    }
}

#[test]
fn the_declared_allowlists_name_only_files_that_exist_and_no_authority_but_the_issuer() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (rel, _) in DECLARED_READERS {
        assert!(src.join(rel).is_file(), "{rel} is on the list but missing");
        assert!(!admin_or_launcher(rel), "{rel} is authority code");
    }
    for (rel, _) in DECLARED_WRITERS {
        assert!(src.join(rel).is_file(), "{rel} is on the list but missing");
        assert!(
            !admin_or_launcher(rel) || DECLARED_ISSUERS.contains(rel),
            "{rel} is authority code and not the issuer"
        );
    }
    for rel in DECLARED_ISSUERS {
        assert!(
            DECLARED_WRITERS.iter().any(|(w, _)| w == rel),
            "{rel} is an issuer but not on the writer list"
        );
    }
}

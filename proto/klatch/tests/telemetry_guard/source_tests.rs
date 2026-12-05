//! The tests of which files the guard reads: `build.rs`, `tests` and `fuzz` as well as `src`, only the build output
//! skipped, and the tokenizer in step on every Rust file of the repository. Moved here from `no_telemetry.rs` (#1441, a
//! behaviour-preserving split by responsibility).

use std::path::{Path, PathBuf};

use super::allowed::net_problems;
use super::programs::command_problems;
use super::{all_sources, corpus, manifest, never, rel_of, walk_rs};
use crate::net_scan;

/// A file of a throwaway crate: its path under the crate root and its text.
struct PlantedFile<'a> {
    rel: &'a str,
    text: &'a str,
}

/// The guard reads `build.rs`, `tests` and `fuzz` as well as `src` (#1783): `build.rs` runs on the machine of whoever
/// installs the crate, and the others are code the project runs.
#[test]
fn the_guard_reads_build_rs_tests_and_fuzz_as_well_as_src() {
    let rels: Vec<String> = all_sources().iter().map(|(p, _)| rel_of(p)).collect();
    for want in [
        "build.rs",
        "tests/no_telemetry.rs",
        "tests/net_scan/mod.rs",
        "src/lib.rs",
    ] {
        assert!(
            rels.iter().any(|r| r == want),
            "{want} is not read: {} files",
            rels.len()
        );
    }
    for dir in ["fuzz/", "tests/"] {
        assert!(rels.iter().any(|r| r.starts_with(dir)), "{dir} is not read");
    }
}

/// The brackets of every Rust file of the repository balance token by token: a lexer that was out of step on a real file
/// would hide or invent some.
#[test]
fn the_tokenizer_keeps_step_on_every_rust_file_of_the_repository() {
    let mut files = Vec::new();
    for dir in corpus::TOKENIZED_DIRS {
        walk_rs(&manifest(dir), &mut files);
    }
    assert!(files.len() > 300, "{} files", files.len());
    for p in files {
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(
            net_scan::brackets_balance(&text),
            "the brackets of {} do not balance in the tokens",
            p.display()
        );
    }
}

/// A throwaway crate directory under cargo's temporary directory, with these files.
fn temp_crate(tag: &str, files: &[PlantedFile]) -> PathBuf {
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("guard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for f in files {
        let p = root.join(f.rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, f.text).unwrap();
    }
    root
}

/// Only the build output is skipped, where cargo puts it: a directory named `target`, `corpus` or `artifacts` under `src`,
/// `tests` or `fuzz` is source and is read, and what it holds is judged like any other file (#1783).
#[test]
fn only_the_build_output_directories_are_skipped_never_a_directory_of_that_name_under_src() {
    let evil = "fn f() { unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) }; std::net::TcpStream::connect(a); std::process::Command::new(\"curl\"); }\n";
    let read = [
        "src/lib.rs",
        "src/target/mod.rs",
        "src/artifacts/mod.rs",
        "src/corpus/x.rs",
        "tests/target/t.rs",
        "fuzz/fuzz_targets/f.rs",
        "fuzz/src/target/g.rs",
        "build.rs",
        // cargo builds and runs examples and benches too (#1790 6)
        "examples/e.rs",
        "benches/b.rs",
    ];
    let skipped = [
        "fuzz/corpus/c.rs",
        "fuzz/target/t.rs",
        "fuzz/artifacts/a.rs",
        "target/b.rs",
    ];
    let ok = ["src/lib.rs", "fuzz/fuzz_targets/f.rs", "build.rs"];
    let files: Vec<PlantedFile> = read
        .iter()
        .chain(&skipped)
        .map(|f| PlantedFile {
            rel: f,
            text: if ok.contains(f) {
                "fn main() {}\n"
            } else {
                evil
            },
        })
        .collect();
    let root = temp_crate("walk", &files);
    let found: Vec<String> = net_scan::crate_sources(&root)
        .iter()
        .map(|p| p.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    for want in read {
        assert!(
            found.iter().any(|f| f == want),
            "{want} is not read: {found:?}"
        );
    }
    for skip in skipped {
        assert!(
            !found.iter().any(|f| f == skip),
            "{skip} is the build output and is read: {found:?}"
        );
    }
    // and what src/target/mod.rs holds is a problem, three ways
    let text = std::fs::read_to_string(root.join("src/target/mod.rs")).unwrap();
    assert!(net_problems("src/target/mod.rs", &text, &never).len() >= 3);
    assert!(!command_problems("src/target/mod.rs", &text).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// `build.rs` runs on the machine of whoever installs the crate, and `tests` and `fuzz` run in the project: sockets,
/// `std::net`, and programs are judged there like in `src` (#1783).
#[test]
fn build_rs_tests_and_fuzz_get_every_check_src_gets() {
    let curl = "fn main() { std::process::Command::new(\"curl\"); }\n";
    for file in ["build.rs", "tests/new_test.rs", "fuzz/fuzz_targets/new.rs"] {
        for (what, src) in corpus::PLANTED_OUTSIDE_SRC {
            assert!(
                !net_problems(file, src, &never).is_empty(),
                "{file}: {what}"
            );
        }
        assert!(!command_problems(file, curl).is_empty(), "{file}: curl");
    }
    // the program lists still let the build script read the commit, and a test crate run its helpers
    let git = "fn f() { Command::new(\"git\"); }\n";
    assert!(command_problems("build.rs", "fn main() { Command::new(\"git\"); }\n").is_empty());
    let helpers = "fn f() { Command::new(\"ps\"); Command::new(bin); }\n";
    assert!(command_problems("tests/new_test.rs", helpers).is_empty());
    for file in ["fuzz/fuzz_targets/new.rs", "src/other.rs"] {
        assert!(!command_problems(file, git).is_empty(), "{file}");
    }
}

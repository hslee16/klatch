//! The tests of the program-start rule: which files may start which programs, and that every way to start one is found.
//! Moved here from `no_telemetry.rs` (#1441, a behaviour-preserving split by responsibility).

use super::programs::{
    FIXED_PATH_SPAWNERS, PROGRAM_FILES, TEST_ONLY_SPAWNERS, command_problems, is_test_only_spawner,
};
use super::{all_sources, corpus, manifest, never, parent_text, rel_of};
use crate::net_scan;

/// A throwaway source, and the path it is judged as.
struct Planted<'a> {
    rel: &'a str,
    src: &'a str,
}

impl Planted<'_> {
    /// Whether the file at `rel` may start what `src` starts.
    fn runs_cleanly(&self) -> bool {
        command_problems(self.rel, self.src).is_empty()
    }
}

#[test]
fn the_source_runs_only_the_programs_it_is_known_to_run() {
    let mut problems = Vec::new();
    for (path, text) in all_sources() {
        problems.extend(command_problems(&rel_of(&path), &text));
    }
    assert!(
        problems.is_empty(),
        "a program is started that this file may not start:\n{}",
        problems.join("\n")
    );
}

const EXEMPT_PATH: &str = "src/a/survivor_tests.rs";

fn exempt_with(rel: &str, parent: &dyn Fn(&str) -> Option<String>) -> bool {
    is_test_only_spawner(rel, &[EXEMPT_PATH], parent)
}

/// A parent whose text is `text`.
fn parent_of(text: &'static str) -> impl Fn(&str) -> Option<String> {
    move |_: &str| Some(text.to_string())
}

#[test]
fn a_test_module_is_exempt_only_by_exact_path_and_only_when_declared_under_cfg_test() {
    let declared = parent_of("#[cfg(test)]\nmod survivor_tests;\n");
    assert!(exempt_with(EXEMPT_PATH, &declared));
    // the same file name in another directory is not exempt, whatever its parent says
    for other in [
        "src/b/survivor_tests.rs",
        "src/a/b/survivor_tests.rs",
        "src/a/survivor_tests.rs.bak",
    ] {
        assert!(!exempt_with(other, &declared), "{other}");
    }
    // listed, but the parent declares it without #[cfg(test)], with cfg(not(test)), or not at all
    for text in [
        "mod survivor_tests;\n",
        "#[cfg(not(test))]\nmod survivor_tests;\n",
        "#[cfg(test)]\nmod other_tests;\n",
        "#[cfg(test)]\nfn f() {}\nmod survivor_tests;\n",
    ] {
        assert!(!exempt_with(EXEMPT_PATH, &parent_of(text)), "{text}");
    }
    assert!(!exempt_with(EXEMPT_PATH, &never));
    // another attribute between the cfg and the module is fine
    assert!(exempt_with(
        EXEMPT_PATH,
        &parent_of("#[cfg(test)]\n#[allow(dead_code)]\nmod survivor_tests;\n")
    ));
}

#[test]
fn every_listed_test_only_spawner_exists_and_is_declared_under_cfg_test_in_the_real_source() {
    for rel in TEST_ONLY_SPAWNERS {
        assert!(
            manifest(rel).is_file(),
            "{rel} is listed but does not exist: remove it from TEST_ONLY_SPAWNERS"
        );
        assert!(
            is_test_only_spawner(rel, TEST_ONLY_SPAWNERS, &parent_text),
            "{rel}: its parent does not declare it as #[cfg(test)] mod ...;"
        );
    }
}

#[test]
fn a_fixed_path_spawner_is_exempt_by_exact_path_and_runs_exactly_one_program() {
    let call = "fn f() { let mut c = Command::new(program); }";
    assert!(command_problems("src/harness/ps_snapshot.rs", call).is_empty());
    for other in ["src/harness/other.rs", "src/x/src/harness/ps_snapshot.rs"] {
        assert!(!command_problems(other, call).is_empty(), "{other}");
    }
    for rel in FIXED_PATH_SPAWNERS {
        let text = std::fs::read_to_string(manifest(rel)).expect("a listed spawner exists");
        assert_eq!(text.matches("Command::new(").count(), 1, "{rel}");
    }
}

/// Every way to start a program that is not `Command::new("literal")` called at once, and a name allowed in one file is
/// not allowed in another, nor outside test code where it is a test helper (#1783).
#[test]
fn programs_are_found_by_identifier_and_each_name_is_allowed_only_where_it_is_listed() {
    for (what, src) in corpus::PLANTED_PROGRAM_STARTS {
        let planted = Planted {
            rel: "src/some/new_file.rs",
            src,
        };
        assert!(!planted.runs_cleanly(), "not flagged: {what}");
    }
    // sh is listed for three files, and only inside #[cfg(test)] items there
    let outside = "fn f() { std::process::Command::new(\"sh\").arg(\"-c\"); }\n";
    let inside =
        "#[cfg(test)]\nmod tests { fn f() { std::process::Command::new(\"sh\").arg(\"-c\"); } }\n";
    for rel in [
        "src/harness/process.rs",
        "src/keys/linux.rs",
        "src/proof/filelimit.rs",
    ] {
        let at = |src| Planted { rel, src };
        assert!(!at(outside).runs_cleanly(), "{rel} outside test code");
        assert!(at(inside).runs_cleanly(), "{rel} inside test code");
    }
    let judge = Planted {
        rel: "src/gateway/claude_judge.rs",
        src: inside,
    };
    assert!(!judge.runs_cleanly(), "claude_judge may not run sh");
    // git is the member scope's and the build script's; claude is two files'; a name does not travel to another file
    let run = |p: &str| format!("fn f() {{ Command::new(\"{p}\"); }}\n");
    let clean_at = |rel, program: &str| {
        Planted {
            rel,
            src: &run(program),
        }
        .runs_cleanly()
    };
    assert!(clean_at("src/member/scope.rs", "git"));
    assert!(!clean_at("src/keys/linux.rs", "git"));
    assert!(!clean_at("src/codex.rs", "claude"));
    // every entry of the table is a real call of a real file
    for (prog, file, _) in PROGRAM_FILES {
        let text = std::fs::read_to_string(manifest(file))
            .unwrap_or_else(|_| panic!("{file} does not exist"));
        let found = net_scan::command_uses(&text)
            .iter()
            .any(|u| matches!(u, net_scan::CommandUse::Call { program: Some(p), .. } if p == prog));
        assert!(found, "{file} never starts {prog}: remove the entry");
    }
}

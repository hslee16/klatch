//! Pins of the gaps the reviews of the network guards left open (#1787, #1790): the program checks (`Command` through an
//! impl or an alias, shipped code after a test item, the whole-file scope) and the protected files. The scanner's own
//! cases are in `net_scan/gap_cases.rs`.

use super::allowed::protected_files;
use super::programs::{command_problems, may_run_with};
use super::{CLIENT_CONNECTS, never};

/// `Command` reached by a trait impl or under another name is refused: `impl Mk for Command { .. }` makes a starter
/// `Command::mk("curl")` that no `Command::new(` names, and `use Command as Run` hides the type (#1790 4).
#[test]
fn command_through_an_impl_or_an_alias_is_refused() {
    for (what, src) in [
        (
            "an impl of a trait for Command",
            "impl Mk for std::process::Command { fn mk(p: &str) -> Self { Self::new(p) } }\n",
        ),
        (
            "an impl of a trait for a bare Command",
            "use std::process::Command;\nimpl Mk for Command { fn mk(p: &str) -> Self { Self::new(p) } }\n",
        ),
        (
            "an alias of Command",
            "use std::process::Command;\nuse Command as Run;\nfn f() { Run::new(\"curl\"); }\n",
        ),
    ] {
        assert!(
            !command_problems("src/some/new_file.rs", src).is_empty(),
            "accepted: {what}"
        );
    }
    // a plain use is still fine in a listed file
    let git = "use std::process::Command;\nfn f() { Command::new(\"git\"); }\n";
    assert!(command_problems("src/member/scope.rs", git).is_empty());
}

/// Shipped code after a `#[cfg(test)]` item is shipped: a file with a test module and then a shipped `sh` call is refused
/// where `sh` is allowed only inside a test item (#1790 3).
#[test]
fn shipped_sh_after_a_test_item_is_refused() {
    let shipped_after = "#[cfg(test)]\nmod t { fn a() {} }\nfn run() { Command::new(\"sh\"); }\n";
    assert!(!command_problems("src/harness/process.rs", shipped_after).is_empty());
    let inside = "#[cfg(test)]\nmod t { fn a() { Command::new(\"sh\"); } }\n";
    assert!(command_problems("src/harness/process.rs", inside).is_empty());
    let param = "fn f(#[cfg(test)] _x: u8) { Command::new(\"sh\"); }\n";
    assert!(!command_problems("src/harness/process.rs", param).is_empty());
}

/// A program allowed for a whole file needs the file declared `#[cfg(test)] mod name;` by its parent (#1790 8): with no
/// parent, or a parent that declares it without the attribute, the file may not start it.
#[test]
fn a_whole_file_program_needs_its_parent_to_declare_it_under_cfg_test() {
    let rel = "src/session/cancel_hook_tests.rs";
    let under = |_: &str| Some("#[cfg(test)]\nmod cancel_hook_tests;\n".to_string());
    let bare = |_: &str| Some("mod cancel_hook_tests;\n".to_string());
    assert!(may_run_with(rel, "ps", false, &under));
    assert!(!may_run_with(rel, "ps", false, &bare));
    assert!(!may_run_with(rel, "ps", false, &never));
    // and another file of that name is not the listed one
    assert!(!may_run_with(
        "src/session/other_tests.rs",
        "ps",
        false,
        &under
    ));
}

/// A feature-gated client file reached by `#[path]` or `include!` from an ungated file would put its socket into the
/// default build, so the files of `CLIENT_CONNECTS` are protected like the test-only ones (#1790 1).
#[test]
fn the_feature_gated_client_files_are_protected_from_a_path_or_include() {
    let protected = protected_files();
    for c in CLIENT_CONNECTS {
        assert!(protected.contains(&c.file), "{} is not protected", c.file);
    }
}

/// Compiler flags that turn `cfg(test)` on for a build are found in files that are not Rust (#1790 2): `.cargo/config.toml`
/// `rustflags`, `RUSTFLAGS` in a workflow or script, in the spellings those files use. Other cfgs are fine.
#[test]
fn a_flag_that_turns_cfg_test_on_is_found_in_any_spelling() {
    use super::cfg_flag::turns_cfg_test_on;
    for (what, text) in [
        (
            "rustflags array",
            "[build]\nrustflags = [\"@C@\", \"test\"]\n",
        ),
        ("rustflags string", "[build]\nrustflags = \"@C@ test\"\n"),
        ("equals form", "rustflags = [\"@C@=test\"]\n"),
        (
            "env in a workflow",
            "env:\n  RUSTFLAGS: @C@ test -D warnings\n",
        ),
        (
            "single quoted",
            "RUSTFLAGS='@C@  test' cargo build --release\n",
        ),
        (
            "split over lines",
            "RUSTFLAGS=\"-D warnings \\\n  @C@ \\\n  test\" cargo build\n",
        ),
        (
            "target table",
            "[target.x86_64-unknown-linux-gnu]\nrustflags = [\"-C\", \"opt-level=3\", \"@C@\", \"test\"]\n",
        ),
    ] {
        // the flag is spelled out here, so the source scan would take these strings for the real thing
        let text = text.replace("@C@", &["--c", "fg"].concat());
        assert!(turns_cfg_test_on(&text), "missed: {what}");
    }
    for (what, text) in [
        ("shuttle", "RUSTFLAGS=\"--cfg shuttle\" cargo test\n"),
        ("kani", "rustflags = [\"--cfg\", \"kani\"]\n"),
        (
            "a feature named test",
            "RUSTFLAGS='--cfg feature=\"test\"'\n",
        ),
        (
            "the word test elsewhere",
            "cargo test --release # --cfg is not used\n",
        ),
        ("no flags", "[build]\njobs = 2\n"),
    ] {
        assert!(!turns_cfg_test_on(text), "false alarm: {what}");
    }
}

/// No cargo config, workflow, script or installer of the repository turns `cfg(test)` on (#1790 2).
#[test]
fn no_build_file_of_the_repository_turns_cfg_test_on() {
    let found = super::cfg_flag::cfg_test_flag_files();
    assert!(found.is_empty(), "turns cfg(test) on: {found:?}");
}

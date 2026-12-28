//! `klatch convention` prints the text a parent pastes into a subagent's brief (#491): the convention, with this
//! binary's own path and a name for the child, so the child never has to guess either.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    // No store, no home and no name: the command must work for a parent that has not joined anything.
    Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .args(args)
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout.clone()).unwrap()
}

#[test]
fn it_prints_the_convention_with_the_path_of_the_binary_that_ran() {
    let t = text(&run(&["convention"]));
    let bin = env!("CARGO_BIN_EXE_klatch");
    assert!(t.contains(klatch::domain::CONVENTION_MARKER), "{t}");
    assert!(t.contains(&format!("{bin} --discover wait lobby")), "{t}");
}

#[test]
fn a_name_goes_in_front_of_every_command_so_a_child_does_not_share_its_parents() {
    let t = text(&run(&["convention", "--name", "fixer-1"]));
    let bin = env!("CARGO_BIN_EXE_klatch");
    assert!(
        t.contains(&format!("KLATCH_NAME=fixer-1 {bin} --discover join lobby")),
        "{t}"
    );
    assert!(
        t.contains(&format!("KLATCH_NAME=fixer-1 {bin} --discover post lobby")),
        "{t}"
    );
}

#[test]
fn without_a_name_it_tells_the_child_to_pick_a_unique_one() {
    let t = text(&run(&["convention"]));
    assert!(t.contains("KLATCH_NAME=<your-unique-name>"), "{t}");
}

#[test]
fn a_name_that_could_carry_a_shell_command_is_refused() {
    let o = run(&["convention", "--name", "x; rm -rf ~"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("name"));
}

#[test]
fn it_says_to_use_this_binary_and_not_a_fresh_build() {
    let t = text(&run(&["convention"]));
    assert!(t.contains("not a freshly built"), "{t}");
}

/// #1184: the commands the text teaches are real: each exists with the shape the text shows (a drift test).
#[test]
fn the_commands_the_text_teaches_exist_with_the_shape_it_shows() {
    let bin = env!("CARGO_BIN_EXE_klatch");
    let t = text(&run(&["convention"]));
    for (cmd, shape) in [
        ("dm", "<MEMBER> [BODY]..."),
        ("ask", "<ROOM> [TEXT]..."),
        ("answer", "<ROOM> <NUMBER> [TEXT]..."),
        ("find", "<ROOM> <TEXT>..."),
    ] {
        assert!(
            t.contains(&format!("{bin} --discover {cmd} ")),
            "{cmd}: {t}"
        );
        let h = text(&run(&[cmd, "--help"]));
        assert!(
            h.contains(shape),
            "`klatch {cmd} --help` has no {shape}: {h}"
        );
    }
}

#[test]
fn compact_is_the_short_brief_for_a_worker_and_keeps_the_name_and_room() {
    let compact = text(&run(&[
        "convention",
        "--compact",
        "--name",
        "w1",
        "--room",
        "work",
    ]));
    let full = text(&run(&["convention", "--name", "w1", "--room", "work"]));
    let bin = env!("CARGO_BIN_EXE_klatch");
    assert!(
        compact.starts_with(klatch::domain::COMPACT_MARKER),
        "{compact}"
    );
    assert!(
        compact.contains(&format!("KLATCH_NAME=w1 {bin} --discover claim work")),
        "{compact}"
    );
    assert!(
        compact.len() * 2 < full.len(),
        "{} against {} bytes",
        compact.len(),
        full.len()
    );
}

/// #3077: the team block (#3056) alone, for a harness extension that found an open goal in its room.
#[test]
fn team_prints_only_the_team_block_for_the_room() {
    let t = text(&run(&["convention", "--team", "--room", "work"]));
    let bin = env!("CARGO_BIN_EXE_klatch");
    assert!(t.starts_with(klatch::domain::TEAM_MARKER), "{t}");
    assert!(t.contains(&format!("{bin} --discover board work")), "{t}");
    assert!(!t.contains(klatch::domain::CONVENTION_MARKER), "{t}");
    let o = run(&["convention", "--team", "--compact"]);
    assert!(!o.status.success());
}

#[test]
fn the_parent_is_reminded_of_the_part_brief_outside_the_pasted_text() {
    for args in [&["convention"][..], &["convention", "--subagent"][..]] {
        let o = run(args);
        let pasted = text(&o);
        let note = String::from_utf8(o.stderr.clone()).unwrap();
        for line in ["Output:", "Where to look:", "Not yours:", "Done when:"] {
            assert!(note.contains(line), "{args:?} {note}");
            assert!(!pasted.contains(line), "{args:?} {pasted}");
        }
    }
    assert_eq!(
        text(&run(&["convention"])),
        text(&run(&["convention", "--subagent"]))
    );
}

#[test]
fn the_other_forms_of_the_convention_carry_no_part_brief_reminder() {
    for args in [
        &["convention", "--compact"][..],
        &["convention", "--team"][..],
    ] {
        let o = run(args);
        assert!(o.status.success());
        assert!(o.stderr.is_empty(), "{args:?}");
    }
    assert!(
        !run(&["convention", "--subagent", "--compact"])
            .status
            .success()
    );
}

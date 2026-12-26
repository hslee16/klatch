//! #3054: a shared goal and its parts. `klatch goal`, `part` and `part-done` post the words; the board lists them; a
//! part is held by an ordinary claim on `part:<N>`. klatch assigns nothing and closes nothing.
mod common;

use common::*;

/// The number the board prints in front of `needle` on its goal line or part line (`#N` or `part #N`).
fn number_before(board: &str, needle: &str) -> String {
    let line = board
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle}: {board}"));
    let at = line
        .find('#')
        .unwrap_or_else(|| panic!("no number: {line}"))
        + 1;
    line[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect()
}

fn setup() -> (Home, String, [String; 3]) {
    let h = Home::new();
    h.ok("lead", &["join", "lobby"]);
    h.ok("dev1", &["join", "lobby"]);
    h.ok("dev2", &["join", "lobby"]);
    h.ok("lead", &["goal", "lobby", "ship the parser"]);
    let g = number_before(&h.ok("lead", &["board", "lobby"]), "ship the parser");
    h.ok("lead", &["part", "lobby", &g, "write the lexer"]);
    let lexer = number_before(&h.ok("lead", &["board", "lobby"]), "write the lexer");
    h.ok(
        "lead",
        &["part", "lobby", &g, "--after", &lexer, "write the grammar"],
    );
    h.ok("lead", &["part", "lobby", &g, "write the docs"]);
    let b = h.ok("lead", &["board", "lobby"]);
    let parts = [
        lexer,
        number_before(&b, "write the grammar"),
        number_before(&b, "write the docs"),
    ];
    (h, g, parts)
}

#[test]
fn a_goal_with_three_parts_is_on_the_board_and_a_part_after_another_is_blocked_until_it_is_done() {
    let (h, _g, [lexer, grammar, _docs]) = setup();
    let b = h.ok("dev1", &["board", "lobby"]);
    assert!(b.contains("goals:"), "{b}");
    assert!(b.contains("0 of 3 parts done"), "{b}");
    assert!(
        b.contains(&format!(
            "part #{grammar} blocked by #{lexer}: write the grammar"
        )),
        "{b}"
    );
    h.ok("dev1", &["part-done", "lobby", &lexer]);
    let b = h.ok("dev1", &["board", "lobby"]);
    assert!(
        b.contains(&format!("part #{grammar} open: write the grammar")),
        "{b}"
    );
    assert!(
        b.contains(&format!("part #{lexer} done: write the lexer")),
        "{b}"
    );
}

#[test]
fn a_held_part_names_its_holder_and_a_second_claim_is_refused_with_who_holds_it() {
    let (h, _g, [lexer, ..]) = setup();
    h.ok("dev1", &["claim", "lobby", &format!("part:{lexer}")]);
    let refused = h.fail("dev2", &["claim", "lobby", &format!("part:{lexer}")]);
    assert!(refused.contains("dev1"), "{refused}");
    let b = h.ok("lead", &["board", "lobby"]);
    assert!(
        b.contains(&format!("part #{lexer} held by dev1: write the lexer")),
        "{b}"
    );
}

#[test]
fn a_room_without_a_goal_has_no_goals_section_and_empty_text_is_refused() {
    let h = Home::new();
    h.ok("lead", &["join", "lobby"]);
    assert!(!h.ok("lead", &["board", "lobby"]).contains("goals:"));
    assert!(h.fail("lead", &["goal", "lobby"]).contains("text"));
}

#[test]
fn goal_check_prints_one_line_per_warning_and_nothing_for_a_well_formed_goal() {
    let (h, g, _) = setup();
    assert_eq!(h.ok("lead", &["goal-check", "lobby", &g]).trim(), "");
    let h = Home::new();
    h.ok("lead", &["join", "lobby"]);
    h.ok("lead", &["goal", "lobby", "ship it"]);
    let g = number_before(&h.ok("lead", &["board", "lobby"]), "ship it");
    h.ok("lead", &["part", "lobby", &g, "first"]);
    let a = number_before(&h.ok("lead", &["board", "lobby"]), "first");
    h.ok("lead", &["part", "lobby", &g, "--after", &a, "second"]);
    let b = number_before(&h.ok("lead", &["board", "lobby"]), "second");
    h.ok("lead", &["part", "lobby", &g, "--after", &b, "third"]);
    let out = h.ok("lead", &["goal-check", "lobby", &g]);
    assert!(out.starts_with("pipeline:"), "{out}");
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(
        !out.contains("second"),
        "a warning never repeats part text: {out}"
    );
    // advice only: the record is as it was
    assert!(
        h.ok("lead", &["board", "lobby"])
            .contains("0 of 3 parts done")
    );
}

#[test]
fn goal_check_of_a_goal_that_is_not_open_is_an_error_and_says_so() {
    let h = Home::new();
    h.ok("lead", &["join", "lobby"]);
    assert!(
        h.fail("lead", &["goal-check", "lobby", "99"])
            .contains("no open goal")
    );
}

#[test]
fn wait_part_returns_the_moment_the_part_is_done_and_names_the_holder_at_the_timeout() {
    let (h, _g, [lexer, ..]) = setup();
    h.ok("dev1", &["claim", "lobby", &format!("part:{lexer}")]);
    let timed = h.ok("dev2", &["wait-part", "lobby", &lexer, "--timeout", "0"]);
    assert!(timed.contains("held by dev1"), "{timed}");
    let waiter = h.spawn("dev2", &["wait-part", "lobby", &lexer, "--timeout", "30"]);
    std::thread::sleep(std::time::Duration::from_millis(3000));
    h.ok("dev1", &["part-done", "lobby", &lexer]);
    let out = waiter.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains(&format!("part #{lexer} is done")), "{text}");
}

#[test]
fn wait_part_says_so_when_the_holder_lets_go_without_finishing_and_refuses_an_unknown_part() {
    let (h, _g, [lexer, ..]) = setup();
    h.ok("dev1", &["claim", "lobby", &format!("part:{lexer}")]);
    let waiter = h.spawn("dev2", &["wait-part", "lobby", &lexer, "--timeout", "30"]);
    std::thread::sleep(std::time::Duration::from_millis(3000));
    h.ok("dev1", &["release", "lobby", &format!("part:{lexer}")]);
    let out = waiter.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("dev1 held it and released it"), "{text}");
    assert!(
        h.fail("dev2", &["wait-part", "lobby", "999", "--timeout", "0"])
            .contains("no open goal")
    );
}

#[test]
fn goal_path_names_the_chain_of_parts_that_ended_last_and_the_members_who_finished_them() {
    let (h, g, [lexer, grammar, docs]) = setup();
    assert!(
        h.ok("lead", &["goal-path", "lobby", &g])
            .contains("no part of goal")
    );
    h.ok("dev1", &["part-done", "lobby", &lexer]);
    h.ok("dev2", &["part-done", "lobby", &docs]);
    h.ok("dev1", &["part-done", "lobby", &grammar]);
    let out = h.ok("lead", &["goal-path", "lobby", &g]);
    assert!(out.contains(&format!("goal #{g}:")), "{out}");
    assert!(out.contains(&format!("#{lexer} by dev1")), "{out}");
    assert!(out.contains(&format!("#{grammar} by dev1")), "{out}");
    assert!(out.contains("serial tail:"), "{out}");
    assert!(!out.contains("write the"), "no part text: {out}");
    // a goal whose parts are all done has left the board's list but its path can still be read
    assert!(!h.ok("lead", &["board", "lobby"]).contains("goals:"));
    assert!(
        h.fail("lead", &["goal-path", "lobby", "999"])
            .contains("no goal")
    );
}

#[test]
fn goal_check_reads_claimed_paths_and_stats_counts_pipeline_shaped_goals() {
    let (h, g, [lexer, grammar, _docs]) = setup();
    h.ok("dev1", &["claim", "lobby", &format!("part:{lexer}")]);
    h.ok("dev1", &["claim", "lobby", "src"]);
    h.ok("dev2", &["claim", "lobby", &format!("part:{grammar}")]);
    // an exclusive claim cannot be taken under dev1's, so dev1 lets go of the directory in between
    h.ok("dev1", &["release", "lobby", "src"]);
    h.ok("dev2", &["claim", "lobby", "src/a.rs"]);
    h.ok("dev1", &["claim", "lobby", "src/a.rs.bak"]);
    let apart = h.ok("lead", &["goal-check", "lobby", &g]);
    assert!(!apart.contains("overlap:"), "{apart}");
    h.ok("lead", &["part", "lobby", &g, "test src/a.rs"]);
    let out = h.ok("lead", &["goal-check", "lobby", &g]);
    assert!(
        out.contains("overlap:") && out.contains("src/a.rs"),
        "{out}"
    );
    let stats = h.ok("lead", &["stats", "lobby"]);
    assert!(
        stats.contains("goals of 3 or more parts: 1, pipeline-shaped: 0"),
        "{stats}"
    );
}

//! The command lines of the summary footer.

use super::*;

/// The command lines of the footer: every line that starts with `    klatch `.
fn commands(out: &str) -> Vec<String> {
    out.lines()
        .filter(|l| l.starts_with("    klatch "))
        .map(|l| l.trim().to_string())
        .collect()
}

#[test]
fn every_printed_command_is_a_whole_runnable_line_with_its_explanation_above() {
    let mut r = room("lobby");
    r.claims = vec![claim("src/x", "holder-1", 100)];
    r.board.asks = vec![ask(9, "bob", 700, false)];
    let out = render_summary(&[r], 0, 0, NOW);
    let cmds = commands(&out);
    assert_eq!(
        cmds,
        [
            "klatch admin remove --room=lobby -- holder-1",
            "klatch answer -- lobby 9 \"closed by the human\"",
            "klatch mute -- lobby",
            "klatch admin pause",
        ]
    );
    let lines: Vec<&str> = out.lines().collect();
    for (i, l) in lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("    klatch "))
    {
        assert!(
            !l.contains('(') && !l.contains('#'),
            "not a bare command: {l}"
        );
        assert!(lines[i - 1].starts_with("  - "), "no explanation above {l}");
    }
}

#[test]
fn names_that_start_with_a_dash_stay_after_a_double_dash() {
    let mut r = room("--all-rooms");
    r.claims = vec![claim("p", "-rf", 100)];
    r.board.asks = vec![ask(2, "-h", 50, false)];
    let out = render_summary(&[r], 0, 0, NOW);
    let cmds = commands(&out);
    assert!(
        cmds.contains(&"klatch admin remove --room=--all-rooms -- -rf".to_string()),
        "{cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| c.starts_with("klatch answer -- --all-rooms 2 ")),
        "{cmds:?}"
    );
    assert!(
        cmds.contains(&"klatch mute -- --all-rooms".to_string()),
        "{cmds:?}"
    );
}

#[test]
fn a_lapsed_claim_gets_no_admin_remove() {
    let mut r = room("lobby");
    r.claims = vec![claim("gone", "ghost", -5)];
    let out = render_summary(&[r], 0, 0, NOW);
    assert!(!out.contains("admin remove"), "{out}");
}

#[test]
fn a_room_name_outside_the_plain_alphabet_gets_no_command_of_any_kind() {
    let mut r = room("bad room;x");
    r.claims = vec![claim("p", "holder", 100)];
    r.board.asks = vec![ask(2, "bob", 50, false)];
    let out = render_summary(&[r], 0, 0, NOW);
    let cmds = commands(&out);
    assert_eq!(cmds, ["klatch admin pause"], "{out}");
}

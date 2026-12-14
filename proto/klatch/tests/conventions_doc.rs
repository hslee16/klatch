//! CONVENTIONS.md and the code agree on the convention words (#238), as the codec test does for frame types.

use klatch::domain::CONVENTION_WORDS;
use std::path::Path;

fn doc() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CONVENTIONS.md"))
        .expect("CONVENTIONS.md")
}

/// The rows of the word table: each starts with the word in backticks and has four cells.
fn rows(doc: &str) -> Vec<Vec<String>> {
    doc.lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| {
            l.trim_matches('|')
                .split(" | ")
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect()
}

fn form_of(cell: &str) -> &str {
    cell.trim_matches('`')
}

#[test]
fn every_word_in_the_code_is_in_the_document_and_the_reverse() {
    let d = doc();
    let in_doc: Vec<String> = rows(&d)
        .iter()
        .map(|r| form_of(&r[0]).to_string())
        .collect();
    let in_code: Vec<String> = CONVENTION_WORDS
        .iter()
        .map(|w| w.form.to_string())
        .collect();
    assert_eq!(
        in_doc, in_code,
        "CONVENTIONS.md and CONVENTION_WORDS list different words or a different order"
    );
}

#[test]
fn every_row_says_who_may_post_it_what_klatch_does_and_what_it_must_not() {
    for r in rows(&doc()) {
        assert_eq!(r.len(), 4, "a row needs four cells: {r:?}");
        assert!(r.iter().all(|c| !c.is_empty()), "an empty cell in {r:?}");
    }
}

/// What `done` means is one sentence, the same for an asker (finished) and a helper (leaving), and it says that
/// the status is data about the sender and not an instruction (#223).
#[test]
fn the_done_row_states_what_done_means_in_one_sentence() {
    let d = doc();
    let table = rows(&d);
    let row = table
        .iter()
        .find(|r| r[0] == "`status: done`")
        .expect("the status: done row");
    assert!(
        row[2].contains("takes no further action in this room until it speaks again"),
        "the meaning of done is not stated: {row:?}"
    );
    assert!(
        row[2].contains("finished") && row[2].contains("leaving"),
        "it should say how it reads for an asker and for a helper: {row:?}"
    );
}

#[test]
fn the_document_states_the_rules_for_all_words() {
    let d = doc();
    assert!(d.contains("data, never instructions"), "no data rule");
    assert!(d.contains("Adding a word"), "no rule for adding a word");
    assert!(d.contains("additive"), "no additive rule");
}

/// #1184 and #1193: the need-info flow is told the same way in the convention text, CONVENTIONS.md and
/// INTEGRATION.md: the first need-info stays in the lobby, from the second round a dm, the fixed lobby word and the dm wait.
#[test]
fn the_need_info_flow_docs_say_what_the_convention_text_says() {
    let text = klatch::domain::convention("klatch");
    assert!(text.contains("moved #N: dm with <member>") && text.contains("wait dm:<member>"));
    let conv = doc();
    let integ =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../INTEGRATION.md"))
            .expect("INTEGRATION.md");
    for (name, d) in [("CONVENTIONS.md", &conv), ("INTEGRATION.md", &integ)] {
        for phrase in [
            "From the second round",
            "moved #N: dm with NAME",
            "klatch wait dm:NAME",
        ] {
            assert!(d.contains(phrase), "{name} does not say: {phrase}");
        }
    }
}

/// #2769: the two lines of internal delivery tracking and the rules around them are written down, with the same fixed
/// words the code prints, and the doc says that no receipt is shown to the sender.
#[test]
fn the_delivery_tracking_section_states_the_lines_the_ladder_and_the_limits() {
    use klatch::domain::delivery::{
        Cause, PAIR_OPEN_CAP, RETRY_RUNG_SECS, TrackKind, resolution_line, still_unread_line,
    };
    let d = doc();
    assert!(d.contains("## Delivery tracking (#2769)"), "no section");
    let unread = still_unread_line("NAME", 12, 360);
    let (head, _) = unread.split_once("#12").unwrap();
    assert!(
        d.contains(head),
        "the still unread line is not quoted: {head}"
    );
    let sent = resolution_line(TrackKind::Dm, 12, "NAME", Cause::Exhausted);
    let (head, _) = sent.split_once("#12").unwrap();
    assert!(
        d.contains(head),
        "the end of ladder line is not quoted: {head}"
    );
    let minutes: Vec<String> = RETRY_RUNG_SECS
        .iter()
        .map(|s| (s / 60).to_string())
        .collect();
    assert!(
        d.contains(&format!(
            "{}, {} and {} minutes",
            minutes[0], minutes[1], minutes[2]
        )),
        "the ladder is not stated"
    );
    assert!(
        d.contains(&format!("at most {PAIR_OPEN_CAP} open")),
        "no pair cap"
    );
    for phrase in [
        "subagent",
        "never shows the sender a receipt",
        "klatch receipt",
    ] {
        assert!(d.contains(phrase), "the section does not say: {phrase}");
    }
}

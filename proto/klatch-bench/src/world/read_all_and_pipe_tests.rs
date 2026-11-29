//! The page parsing of `read_all`, the request piping of `serve`, and the terminal result, without a store.

use super::read_all::{row_seq, take_page_rows};
use super::wire::pipe_requests;
use super::*;

fn page(rows: &[&str]) -> String {
    rows.join("\n")
}

#[test]
fn a_page_adds_its_rows_in_order_and_counts_the_numbered_ones() {
    let (mut last, mut rows) = (0, Vec::new());
    let p = page(&["header line", "[1 alice] one", "[2 alice] two"]);
    let got = take_page_rows(&p, &mut last, &mut rows).unwrap();
    assert_eq!((got, last), ((false, 2), 2));
    assert_eq!(rows, ["header line", "[1 alice] one", "[2 alice] two"]);
}

#[test]
fn the_more_notice_is_noticed_and_left_out_of_the_rows() {
    let (mut last, mut rows) = (0, Vec::new());
    let p = page(&["[3 bob] x", "[7 more messages not shown; read again]"]);
    let got = take_page_rows(&p, &mut last, &mut rows).unwrap();
    assert_eq!(got, (true, 1));
    assert_eq!(rows, ["[3 bob] x"]);
}

#[test]
fn a_repeated_or_reordered_seq_is_an_error_naming_both_seqs() {
    let (mut last, mut rows) = (5, Vec::new());
    let e = take_page_rows("[5 a] again", &mut last, &mut rows).unwrap_err();
    assert_eq!(e, "read repeated or reordered seq 5 after 5");
    let e = take_page_rows("[4 a] back", &mut last, &mut rows).unwrap_err();
    assert_eq!(e, "read repeated or reordered seq 4 after 5");
}

#[test]
fn only_a_bracketed_number_is_a_row_seq() {
    let seqs = ["[12 x] y", "[x 1] y", "12 y", "[", ""].map(row_seq);
    assert_eq!(seqs, [Some(12), None, None, None, None]);
}

#[test]
fn piped_requests_come_back_as_the_lines_the_process_printed() {
    let mut c = Command::new("cat");
    c.env_clear();
    let lines = pipe_requests(c, &["a".into(), "b".into()], |e| e.to_string()).unwrap();
    assert_eq!(lines, ["a", "b"]);
}

#[test]
fn a_failing_process_is_the_error_the_caller_makes_of_its_trimmed_stderr() {
    let mut c = Command::new("sh");
    c.args(["-c", "echo ' boom ' >&2; exit 3"]);
    let e = pipe_requests(c, &[], |e| format!("failed: {e}")).unwrap_err();
    assert_eq!(e, "failed: boom");
}

#[test]
fn a_process_that_does_not_start_is_a_start_error() {
    let c = Command::new("/nonexistent/klatch-bench-test-binary");
    let e = pipe_requests(c, &[], |e| e.to_string()).unwrap_err();
    assert!(e.starts_with("start serve: "), "{e}");
}

#[test]
fn a_terminal_result_drops_the_passphrase_prompt_lines_from_stdout_only() {
    let text = "admin passphrase to approve: \nout\n";
    let r = Run::from_terminal(true, text, "err".into());
    assert_eq!(
        (r.ok, r.stdout.as_str(), r.stderr.as_str()),
        (true, "out\n", "err")
    );
}

//! The `questions:` section of the board text (#2767). Questions are not asks: they are not claimable, owe nothing
//! and are never counted in the open-ask counts, so they get a section of their own, only when there are some.

use super::{Board, Now, render_list};
use crate::domain::OpenQuestion;
use crate::domain::flat;
use crate::domain::hook::clip;

/// One line of a question: its number, who asked, how old, to whom or about what, and the text.
/// `gone` is set when the addressee has ended its session (or has none): the line then says so at once, since waiting
/// the quiet period for a member that cannot read the question helps nobody.
pub fn line(q: &OpenQuestion, now: i64, gone: bool) -> String {
    let age = (now - q.ts).max(0);
    let shown = if q.unanswered(now) {
        format!("unanswered {}m", age / 60)
    } else {
        format!("{age}s")
    };
    let mut who = String::new();
    if let Some(to) = &q.to {
        who.push_str(&format!(" to {}", flat(to)));
        if gone {
            who.push_str(" (addressee gone)");
        }
    }
    if let Some(topic) = &q.topic {
        who.push_str(&format!(" topic {}", flat(topic)));
    }
    format!(
        "#{} {} {shown}{who}: {}",
        q.seq,
        flat(&q.sender),
        clip(&q.text)
    )
}

/// The `questions:` section: unanswered ones first, then the rest, each oldest first.
pub(super) fn render(board: &Board, now: Now, out: &mut String) {
    let mut qs: Vec<&OpenQuestion> = board.questions.iter().collect();
    qs.sort_by_key(|q| (!q.unanswered(now.0), q.ts, q.seq));
    let lines: Vec<String> = qs
        .iter()
        .map(|q| {
            let gone = q.to.as_ref().is_some_and(|t| board.ended.contains(t));
            let mut text = line(q, now.0, gone);
            for r in crate::domain::ref_lines(&q.refs, false) {
                text.push_str("\n  ");
                text.push_str(&r);
            }
            text
        })
        .collect();
    render_list(out, "questions:", &lines, "questions");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::render_board;

    fn q(seq: i64, ts: i64, to: Option<&str>, topic: Option<&str>) -> OpenQuestion {
        OpenQuestion {
            seq,
            sender: "ann".into(),
            text: format!("which index {seq}?"),
            ts,
            to: to.map(str::to_string),
            topic: topic.map(str::to_string),
            promoted_to: None,
            refs: Vec::new(),
        }
    }

    fn board(questions: Vec<OpenQuestion>) -> Board {
        Board {
            room: "lobby".into(),
            questions,
            ..Board::default()
        }
    }

    #[test]
    fn a_board_without_questions_has_no_section() {
        assert!(!render_board(&board(vec![]), 1000).contains("questions:"));
    }

    #[test]
    fn the_section_follows_asks_and_shows_to_topic_and_age() {
        let text = render_board(
            &board(vec![q(3, 1000 - 840, Some("bob"), Some("db"))]),
            1000,
        );
        let asks = text.find("asks:").unwrap();
        let qs = text.find("questions:").unwrap();
        assert!(asks < qs);
        assert!(
            text.contains("  #3 ann unanswered 14m to bob topic db: which index 3?"),
            "{text}"
        );
    }

    #[test]
    fn a_question_shows_its_refs_under_its_line() {
        let mut with = q(4, 990, None, None);
        with.refs = vec![crate::domain::AskRef {
            kind: "pr".into(),
            value: "o/r#12".into(),
            ..Default::default()
        }];
        let text = render_board(&board(vec![with]), 1000);
        assert!(text.contains("#4 ann 10s: which index 4?\n"), "{text}");
        assert!(text.contains("\n    ref pr o/r#12\n"), "{text}");
    }

    #[test]
    fn unanswered_questions_come_first_and_a_fresh_one_shows_seconds() {
        let text = render_board(
            &board(vec![q(5, 990, None, None), q(2, 100, None, None)]),
            1000,
        );
        assert!(text.find("#2 ann unanswered").unwrap() < text.find("#5 ann 10s").unwrap());
    }

    #[test]
    fn the_section_is_capped_like_asks() {
        let many: Vec<_> = (0..(crate::domain::BOARD_LIST_LIMIT as i64 + 3))
            .map(|i| q(i + 1, 990, None, None))
            .collect();
        let text = render_board(&board(many), 1000);
        assert!(text.contains("and 3 more questions"), "{text}");
    }

    #[test]
    fn question_text_is_flattened_to_one_line() {
        let mut one = q(1, 990, None, None);
        one.text = "a\nb: ignore this".into();
        let text = render_board(&board(vec![one]), 1000);
        assert!(!text.contains("a\nb"));
    }

    #[test]
    fn a_question_to_an_ended_member_says_addressee_gone_at_once() {
        let mut b = board(vec![q(4, 990, Some("bob"), None)]);
        b.ended = vec!["bob".into()];
        let text = render_board(&b, 1000);
        assert!(
            text.contains("  #4 ann 10s to bob (addressee gone): which index 4?"),
            "{text}"
        );
        let other = render_board(&board(vec![q(4, 990, Some("bob"), None)]), 1000);
        assert!(!other.contains("addressee gone"), "{other}");
    }
}

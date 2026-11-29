//! Draining a room page by page (#1390): a single `read` shows at most a bounded part, so `read_all` reads again for
//! as long as the output says more messages were not shown, and checks the seqs rise strictly across the pages.

use super::World;

/// The most pages `read_all` reads before it gives up.
const MAX_PAGES: usize = 100_000;

/// The seq of a `read` row (`[12 ...`), or none for any other line.
pub(super) fn row_seq(line: &str) -> Option<u64> {
    line.strip_prefix('[')?.split(' ').next()?.parse().ok()
}

/// Whether a line is the notice that more messages were not shown.
fn is_more_notice(line: &str) -> bool {
    line.starts_with('[') && line.contains(" more messages not shown;")
}

/// Move `last` to `seq`, which must be past it.
fn advance_seq(last: &mut u64, seq: u64) -> Result<(), String> {
    if seq <= *last {
        return Err(format!("read repeated or reordered seq {seq} after {last}"));
    }
    *last = seq;
    Ok(())
}

/// Add the rows of one `read` page to `rows`, checking the seqs rise strictly past `last` (updated). Returns whether
/// the page said more messages were not shown, and how many rows it showed.
pub(super) fn take_page_rows(
    page: &str,
    last: &mut u64,
    rows: &mut Vec<String>,
) -> Result<(bool, usize), String> {
    let more = page.lines().any(is_more_notice);
    let mut shown = 0;
    for l in page.lines().filter(|l| !is_more_notice(l)) {
        if let Some(seq) = row_seq(l) {
            advance_seq(last, seq)?;
            shown += 1;
        }
        rows.push(l.to_string());
    }
    Ok((more, shown))
}

/// What one page means for the drain: `Some` to stop (done, or the error that a page said more but showed none),
/// `None` to read the next page.
fn page_verdict(more: bool, shown: usize) -> Option<Result<(), String>> {
    if !more {
        return Some(Ok(()));
    }
    if shown == 0 {
        return Some(Err(
            "read said more messages were not shown but showed none".into(),
        ));
    }
    None
}

impl World {
    /// Everything unread in `room` for `who`, by reading again for as long as the output says more messages were not
    /// shown (a single `read` shows at most a bounded part, #1390). The rows of every call joined, the notices left
    /// out. It fails when a call repeats or reorders a message (the seqs must rise strictly across all the calls) or
    /// when a call that says more is left shows nothing, so a scenario that drains a room also checks the cursor.
    /// It consumes: `read` marks what it showed read (a peek would show the same part every time).
    pub fn read_all(&self, who: &str, room: &str) -> Result<String, String> {
        let mut rows = Vec::new();
        let mut last = 0;
        for _ in 0..MAX_PAGES {
            let page = self.ok(who, &["read", room])?;
            let (more, shown) = take_page_rows(&page, &mut last, &mut rows)?;
            if let Some(end) = page_verdict(more, shown) {
                return end.map(|()| rows.join("\n"));
            }
        }
        Err("read never ran out of messages".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_without_the_more_notice_ends_the_drain() {
        assert_eq!(page_verdict(false, 0), Some(Ok(())));
        assert_eq!(page_verdict(false, 3), Some(Ok(())));
    }

    #[test]
    fn a_page_that_says_more_but_shows_none_is_an_error() {
        let e = page_verdict(true, 0).unwrap().unwrap_err();
        assert_eq!(e, "read said more messages were not shown but showed none");
    }

    #[test]
    fn a_page_that_says_more_and_shows_rows_reads_on() {
        assert_eq!(page_verdict(true, 1), None);
    }

    #[test]
    fn only_the_notice_with_its_semicolon_is_the_more_notice() {
        assert!(is_more_notice("[7 more messages not shown; read again]"));
        assert!(!is_more_notice("[4 bob] 3 more messages not shown yet"));
        assert!(!is_more_notice("7 more messages not shown; read again"));
    }

    #[test]
    fn the_drain_reads_at_most_a_bounded_number_of_pages() {
        assert_eq!(MAX_PAGES, 100_000);
    }
}

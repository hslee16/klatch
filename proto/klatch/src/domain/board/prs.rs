//! The `prs:` section of the board text.

use super::{Board, Now, render_list};

/// The `prs:` section: only when there are open pull requests. A PR whose merge was only claimed, over a day ago,
/// is counted in one line instead of listed (#2845); `render_board_all` lists it.
pub(super) fn render(board: &Board, now: Now, out: &mut String) {
    let (gone, shown): (Vec<_>, Vec<_>) = board.prs.iter().partition(|p| p.collapsed(now.0));
    let lines: Vec<String> = shown.iter().map(|p| p.line(now.0)).collect();
    let listed = lines.len();
    render_list(out, "prs:", &lines, "prs");
    if gone.is_empty() {
        return;
    }
    if listed == 0 {
        out.push_str("prs:\n");
    }
    out.push_str(&format!(
        "  {} merged PRs collapsed (board --all lists them)\n",
        gone.len()
    ));
}

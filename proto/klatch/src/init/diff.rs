//! A line diff shown before a settings file is written (#1502).

/// The longest-common-subsequence table of two line lists: `table[i][j]` is the length for `a[i..]` and `b[j..]`.
pub(super) fn lcs_table(a: &[&str], b: &[&str]) -> Vec<Vec<usize>> {
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    table
}

/// What the next line of a diff is.
pub(super) enum Step {
    Same,
    Add,
    Remove,
}

/// The next step through two line lists at positions `i` and `j`, following the longest common subsequence.
pub(super) fn next_step(
    a: &[&str],
    b: &[&str],
    lcs: &[Vec<usize>],
    (i, j): (usize, usize),
) -> Step {
    match (a.get(i), b.get(j)) {
        (Some(x), Some(y)) if x == y => Step::Same,
        (Some(_), None) => Step::Remove,
        (None, _) => Step::Add,
        (Some(_), Some(_)) if lcs[i][j + 1] >= lcs[i + 1][j] => Step::Add,
        (Some(_), Some(_)) => Step::Remove,
    }
}

/// A line diff of two texts: removed lines with `-`, added with `+`, unchanged lines with two spaces.
#[cfg(test)]
pub fn diff(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let lcs = lcs_table(&a, &b);
    let (mut i, mut j, mut out) = (0, 0, String::new());
    while i < a.len() || j < b.len() {
        match next_step(&a, &b, &lcs, (i, j)) {
            Step::Same => {
                out.push_str(&format!("  {}\n", a[i]));
                i += 1;
                j += 1;
            }
            Step::Add => {
                out.push_str(&format!("+ {}\n", b[j]));
                j += 1;
            }
            Step::Remove => {
                out.push_str(&format!("- {}\n", a[i]));
                i += 1;
            }
        }
    }
    out
}

/// How many unchanged `hooks` lines are shown around a change in `settings_diff`.
const CONTEXT: usize = 2;

/// The text shown in place of a changed value outside the `hooks` subtree.
const HIDDEN: &str = "(value hidden)";

/// For each line of a pretty-printed settings file, whether it is inside the top-level `hooks` key (#2358).
fn hooks_lines(lines: &[&str]) -> Vec<bool> {
    let mut inside = false;
    lines
        .iter()
        .map(|l| {
            let indent = l.len() - l.trim_start().len();
            if indent == 2 && l.trim_start().starts_with('"') {
                inside = l.trim_start().starts_with("\"hooks\"");
            } else if indent == 0 {
                inside = false;
            }
            inside && indent >= 2
        })
        .collect()
}

/// A changed line outside `hooks` with its value hidden: the key stays, the value does not.
fn hide_value(line: &str) -> String {
    let trimmed = line.trim_start();
    let indent = &line[..line.len() - trimmed.len()];
    // a line that only opens or closes a block holds no value to hide
    let opens = trimmed.ends_with(": {") || trimmed.ends_with(": [");
    if opens || trimmed.chars().all(|c| "{}[],:".contains(c)) {
        return line.to_string();
    }
    match trimmed.strip_prefix('"').and_then(|t| t.split_once("\":")) {
        Some((key, _)) => format!("{indent}\"{key}\": {HIDDEN}"),
        None => format!("{indent}{HIDDEN}"),
    }
}

/// A line klatch writes outside `hooks`: the seat name (#3481). Shown when added, so the person sees what they are
/// asked to pin; a removed one is theirs and stays hidden.
fn klatch_writes(line: &str) -> bool {
    line.trim_start().starts_with("\"KLATCH_NAME\":")
}

/// `diff` with added lines green and removed lines red, when `colour`.
pub fn paint_diff(diff: &str, colour: bool) -> String {
    if !colour {
        return diff.to_string();
    }
    diff.lines()
        .map(|l| match l.chars().next() {
            Some('+') => format!("\x1b[32m{l}\x1b[0m\n"),
            Some('-') => format!("\x1b[31m{l}\x1b[0m\n"),
            _ => format!("{l}\n"),
        })
        .collect()
}

/// The diff of two pretty-printed settings files that is safe to print (#2358): only changed lines, a few lines of
/// `hooks` context around them, and never an unchanged line outside `hooks` (an `env` block may hold tokens). A
/// changed line outside `hooks` shows its key and `(value hidden)`.
pub fn settings_diff(old: &str, new: &str) -> String {
    // lines are compared without their last comma: gaining or losing one before a neighbour is not a change (#3481)
    let (old_lines, new_lines): (Vec<&str>, Vec<&str>) =
        (old.lines().collect(), new.lines().collect());
    let bare = |l: &&'_ str| -> String { l.trim_end_matches(',').to_string() };
    let (a_bare, b_bare): (Vec<String>, Vec<String>) = (
        old_lines.iter().map(bare).collect(),
        new_lines.iter().map(bare).collect(),
    );
    let a: Vec<&str> = a_bare.iter().map(String::as_str).collect();
    let b: Vec<&str> = b_bare.iter().map(String::as_str).collect();
    let (in_a, in_b) = (hooks_lines(&a), hooks_lines(&b));
    let lcs = lcs_table(&a, &b);
    // (marker, text, may be shown as context)
    let mut rows: Vec<(char, String, bool)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        match next_step(&a, &b, &lcs, (i, j)) {
            Step::Same => {
                rows.push((' ', new_lines[j].to_string(), in_a[i] && in_b[j]));
                i += 1;
                j += 1;
            }
            Step::Add => {
                let t = if in_b[j] || klatch_writes(b[j]) {
                    new_lines[j].to_string()
                } else {
                    hide_value(new_lines[j])
                };
                rows.push(('+', t, false));
                j += 1;
            }
            Step::Remove => {
                let t = if in_a[i] {
                    old_lines[i].to_string()
                } else {
                    hide_value(old_lines[i])
                };
                rows.push(('-', t, false));
                i += 1;
            }
        }
    }
    let changed: Vec<usize> = (0..rows.len()).filter(|&k| rows[k].0 != ' ').collect();
    let mut out = String::new();
    let mut last: Option<usize> = None;
    for (k, (mark, text, ctx)) in rows.iter().enumerate() {
        let near = changed.iter().any(|&c| c.abs_diff(k) <= CONTEXT);
        if !(*mark != ' ' || (*ctx && near)) {
            continue;
        }
        if last.is_some_and(|l| k > l + 1) {
            out.push_str("  ...\n");
        }
        out.push_str(&format!("{mark} {text}\n"));
        last = Some(k);
    }
    out
}

//! Advice about a recorded goal (#3070): warnings from facts the record already holds. Read only: klatch never writes
//! or rewrites a plan (DESIGN rule 14). A warning names parts and counts and one path; it never repeats a part's text.

use super::goals::Goal;
use crate::domain::safe_clip;

/// Words in a part's text that mark integration, branch, PR or full-suite work: a serial tail.
const SERIAL_WORDS: [&str; 8] = [
    "integration",
    "integrate",
    "pr",
    "branch",
    "merge",
    "suite",
    "ci",
    "rebase",
];

/// File extensions that make a word in a part's text a path.
const PATH_EXTENSIONS: [&str; 14] = [
    "rs", "py", "md", "toml", "sh", "js", "ts", "json", "yml", "yaml", "c", "h", "go", "txt",
];

/// One line per warning about `goal`; empty for a goal with nothing to say.
pub fn lint_goal(goal: &Goal) -> Vec<String> {
    let parts = &goal.parts;
    let mut out = Vec::new();
    if parts.len() < 3 {
        out.push(format!(
            "small: {} parts; a team adds cost and no parallelism under 3",
            parts.len()
        ));
    }
    let chain = longest_chain(goal);
    if parts.len() >= 3 && chain == parts.len() {
        out.push(format!(
            "pipeline: the chain of {chain} parts is as long as the part count, so the critical path is the sum of the parts, not the longest one"
        ));
    }
    if let Some((seq, waiting)) = foundation(goal) {
        out.push(format!(
            "foundation: part #{seq} is waited on by {waiting} of the other {} parts; one member is the bottleneck while the rest wait",
            parts.len() - 1
        ));
    }
    let tail: Vec<String> = parts
        .iter()
        .filter(|p| is_serial(&p.text))
        .map(|p| format!("#{}", p.seq))
        .collect();
    if !tail.is_empty() {
        out.push(format!(
            "serial: part {} is integration, branch, PR or full-suite work that no member can do in parallel",
            tail.join(", ")
        ));
    }
    out.extend(overlaps(goal));
    out
}

/// The longest run of parts that wait on one another, counted in parts; a cycle stops at the part count.
fn longest_chain(goal: &Goal) -> usize {
    let n = goal.parts.len();
    let mut best = 0;
    for p in &goal.parts {
        let (mut len, mut at) = (1, p.after);
        while let Some(a) = at {
            let Some(prev) = goal.parts.iter().find(|q| q.seq == a) else {
                break;
            };
            len += 1;
            if len > n {
                break;
            }
            at = prev.after;
        }
        best = best.max(len.min(n));
    }
    best
}

/// The part that at least two parts, and at least half of the others, name in `--after`.
fn foundation(goal: &Goal) -> Option<(i64, usize)> {
    let others = goal.parts.len().checked_sub(1)?;
    if goal.parts.len() < 3 {
        return None;
    }
    goal.parts
        .iter()
        .map(|p| {
            (
                p.seq,
                goal.parts.iter().filter(|q| q.after == Some(p.seq)).count(),
            )
        })
        .filter(|&(_, n)| n >= 2 && n * 2 >= others)
        .max_by_key(|&(_, n)| n)
}

fn is_serial(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| SERIAL_WORDS.contains(&w))
}

/// The words of `text` that look like a file path: one with a slash, or one ending in a known extension.
fn paths_in(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| ",;:()\"'`".contains(c)))
        .filter(|w| {
            w.contains('/')
                || w.rsplit_once('.')
                    .is_some_and(|(stem, ext)| !stem.is_empty() && PATH_EXTENSIONS.contains(&ext))
        })
        .map(String::from)
        .collect()
}

/// One warning for each path that two or more parts name.
fn overlaps(goal: &Goal) -> Vec<String> {
    let mut by_path: Vec<(String, Vec<i64>)> = Vec::new();
    for p in &goal.parts {
        for path in paths_in(&p.text) {
            match by_path.iter_mut().find(|(known, _)| *known == path) {
                Some((_, parts)) if !parts.contains(&p.seq) => parts.push(p.seq),
                Some(_) => {}
                None => by_path.push((path, vec![p.seq])),
            }
        }
    }
    by_path
        .into_iter()
        .filter(|(_, parts)| parts.len() > 1)
        .map(|(path, parts)| {
            let names: Vec<String> = parts.iter().map(|s| format!("#{s}")).collect();
            format!(
                "overlap: parts {} both name {} and could collide",
                names.join(" and "),
                safe_clip(&path, 60)
            )
        })
        .collect()
}

//! Advice about a recorded goal (#3070): warnings from facts the record already holds. Read only: klatch never writes
//! or rewrites a plan (DESIGN rule 14). A warning names parts and counts and one path; it never repeats a part's text.

use super::goals::{GOAL_PREFIX, Goal, Part, PartState, parse_part};
use crate::domain::{Claim, claim_overlaps, safe_clip};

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

/// One line per warning about `goal`; empty for a goal with nothing to say. `claims` are the room's live claims: the
/// paths a part's holder claims count as that part's paths.
pub fn lint_goal(goal: &Goal, claims: &[Claim]) -> Vec<String> {
    let parts = &goal.parts;
    let mut out = Vec::new();
    if parts.len() < 3 {
        out.push(format!(
            "small: {} parts; a team adds cost and no parallelism under 3",
            parts.len()
        ));
    }
    let chain = longest_chain(parts);
    if is_pipeline(parts) {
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
    let paths = part_paths(goal, claims);
    if let Some(n) = none_disjoint(parts.len(), &paths) {
        out.push(format!(
            "small: no two of the {n} parts with known paths are disjoint, so a team adds cost and no parallelism"
        ));
    }
    out.extend(overlaps(&paths));
    out
}

/// The longest run of parts that wait on one another, counted in parts; a cycle stops at the part count.
fn longest_chain(parts: &[Part]) -> usize {
    let n = parts.len();
    let mut best = 0;
    for p in parts {
        let (mut len, mut at) = (1, p.after);
        while let Some(a) = at {
            let Some(prev) = parts.iter().find(|q| q.seq == a) else {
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

fn is_pipeline(parts: &[Part]) -> bool {
    parts.len() >= 3 && longest_chain(parts) == parts.len()
}

/// The goals of 3 or more parts in `lines` (room, number, body; numbers are per room) that `counted` takes, and how
/// many of them are pipeline-shaped (#3070). Finished goals count too: the shape is how the goal was launched.
pub fn goal_shapes(lines: &[(&str, i64, &str)], counted: impl Fn(&str, i64) -> bool) -> (i64, i64) {
    let (mut shaped, mut pipeline) = (0, 0);
    for &(room, seq, body) in lines {
        if !body.starts_with(GOAL_PREFIX) || !counted(room, seq) {
            continue;
        }
        let parts: Vec<Part> = lines
            .iter()
            .filter(|l| l.0 == room && l.1 > seq)
            .filter_map(|&(_, at, body)| {
                let (goal, after, _) = parse_part(body)?;
                (goal == seq).then(|| Part {
                    seq: at,
                    text: String::new(),
                    after,
                    state: PartState::Open,
                })
            })
            .collect();
        if parts.len() >= 3 {
            shaped += 1;
            pipeline += i64::from(is_pipeline(&parts));
        }
    }
    (shaped, pipeline)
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

/// Each part's paths: those its text names, and those its holder claims. A work item claim (`part:`, `ticket:`, ...)
/// is no path, and the claims of a member who holds two parts of the goal belong to neither: which one is unknown.
fn part_paths(goal: &Goal, claims: &[Claim]) -> Vec<(i64, Vec<String>)> {
    let holds = |who: &str| {
        let held = |p: &&Part| matches!(&p.state, PartState::Held(h) if h == who);
        goal.parts.iter().filter(held).count()
    };
    goal.parts
        .iter()
        .map(|p| {
            let mut paths = paths_in(&p.text);
            if let PartState::Held(who) = &p.state
                && holds(who) == 1
            {
                let claimed = claims
                    .iter()
                    .filter(|c| &c.owner == who && !c.path.contains(':'));
                paths.extend(claimed.map(|c| c.path.clone()));
            }
            (p.seq, paths)
        })
        .collect()
}

fn share_a_path(a: &[String], b: &[String]) -> bool {
    a.iter().any(|x| b.iter().any(|y| claim_overlaps(x, y)))
}

/// The number of parts with known paths, when a goal of 3 or more parts has at least two of them and no two disjoint.
fn none_disjoint(parts: usize, paths: &[(i64, Vec<String>)]) -> Option<usize> {
    let known: Vec<&Vec<String>> = paths
        .iter()
        .map(|p| &p.1)
        .filter(|p| !p.is_empty())
        .collect();
    let apart = known
        .iter()
        .enumerate()
        .any(|(i, a)| known[i + 1..].iter().any(|b| !share_a_path(a, b)));
    (parts >= 3 && known.len() >= 2 && !apart).then_some(known.len())
}

/// The paths two parts both touch, the deeper of each pair.
fn shared_paths<'a>(mine: &'a [String], theirs: &'a [String]) -> impl Iterator<Item = &'a str> {
    let pairs = mine
        .iter()
        .flat_map(move |x| theirs.iter().map(move |y| (x, y)));
    pairs
        .filter(|(x, y)| claim_overlaps(x, y))
        .map(|(x, y)| if x.len() >= y.len() { x } else { y }.as_str())
}

/// Puts `parts` under `path` once each, keeping the paths in the order first seen.
fn add_parts<'a>(by_path: &mut Vec<(&'a str, Vec<i64>)>, path: &'a str, parts: [i64; 2]) {
    let at = by_path.iter().position(|(known, _)| *known == path);
    let at = at.unwrap_or_else(|| {
        by_path.push((path, Vec::new()));
        by_path.len() - 1
    });
    for seq in parts {
        if !by_path[at].1.contains(&seq) {
            by_path[at].1.push(seq);
        }
    }
}

/// One warning for each path that two or more parts touch: of two paths where one covers the other, the deeper one is
/// named, so a claimed directory does not put the parts under it together.
fn overlaps(paths: &[(i64, Vec<String>)]) -> Vec<String> {
    let mut by_path: Vec<(&str, Vec<i64>)> = Vec::new();
    for (i, (a, mine)) in paths.iter().enumerate() {
        for (b, theirs) in &paths[i + 1..] {
            for path in shared_paths(mine, theirs) {
                add_parts(&mut by_path, path, [*a, *b]);
            }
        }
    }
    by_path
        .into_iter()
        .map(|(path, mut parts)| {
            parts.sort_unstable();
            let names: Vec<String> = parts.iter().map(|s| format!("#{s}")).collect();
            format!(
                "overlap: parts {} touch {} and could collide",
                names.join(" and "),
                safe_clip(path, 60)
            )
        })
        .collect()
}

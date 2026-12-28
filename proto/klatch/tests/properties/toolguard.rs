//! `judge_tool` against a plain table (#3234): each held claim is one row, a row counts when every column says so, and
//! paths are compared as lists of segments, so nothing here shares the judge's own path or scope code.

use hegel::TestCase;
use hegel::generators as gs;
use klatch::domain::{Asker, Claim, Held, ToolCall, ToolVerdict, judge_tool};

const NOW: i64 = 1_000;
const EDITORS: [&str; 5] = ["Edit", "Write", "MultiEdit", "NotebookEdit", "apply_patch"];
const TOOLS: [&str; 8] = [
    "Edit",
    "Bash",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "apply_patch",
    "Read",
    "bash",
];
const PATHS: [&str; 16] = [
    "src",
    "src/api.rs",
    "src/api.rsx",
    "srcs",
    "/w/src",
    "/w/src/api.rs",
    "./src//api.rs",
    "src/x/../api.rs",
    "../w/src",
    "/w",
    "/x/..",
    "other/a.rs",
    "src/",
    "ask:3",
    "/",
    "a",
];
/// The asker's scope is drawn from these too; `*` is the shared scope.
const SCOPES: [&str; 4] = ["", "*", "git:a", "git:b"];
/// What stands between the words of a command: each one ends a word, except the last two.
const JOINS: [&str; 13] = [
    " ", "\n", "'", "\"", "`", ";", "|", "&&", ">", "=", ":", "/", "-",
];

fn one_of<'a>(tc: &TestCase, from: &[&'a str]) -> &'a str {
    from[tc.draw(gs::integers::<usize>().max_value(from.len() - 1))]
}

/// Row `i` of the table. Its room is `r<i>`, which is how a verdict's text says which rows it names.
fn row(tc: &TestCase, i: usize) -> Held {
    let owner = one_of(tc, &["bob", "alice", "carol"]);
    let left = tc.draw(gs::integers::<i64>().min_value(-1).max_value(1));
    Held {
        room: format!("r{i}"),
        claim: Claim {
            path: one_of(tc, &PATHS).into(),
            owner: owner.into(),
            reason: String::new(),
            expires: NOW + left,
            scope: one_of(tc, &SCOPES).into(),
            since: 0,
        },
    }
}

/// `path` taken from `cwd`, as its segments. None is left for the root.
fn segments(path: &str, cwd: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let from = if path.starts_with('/') { "" } else { cwd };
    for seg in from.split('/').chain(path.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s.into()),
        }
    }
    out
}

fn counts(h: &Held, member: &str, scope: &str) -> bool {
    let c = &h.claim;
    let someone_else = c.owner != member;
    let live = c.expires > NOW;
    let on_a_path = c.path != "/" && !c.path.starts_with("ask:") && c.path.len() > 1;
    let same_scope = c.scope == scope || c.scope == "*" || scope == "*";
    someone_else && live && on_a_path && same_scope
}

struct Call {
    tool: &'static str,
    targets: Vec<String>,
    command: String,
    cwd: &'static str,
    scope: &'static str,
}

fn drawn_call(tc: &TestCase) -> Call {
    let targets = (0..tc.draw(gs::integers::<u8>().max_value(2)))
        .map(|_| one_of(tc, &PATHS).to_string())
        .collect();
    let mut command = String::new();
    for _ in 0..tc.draw(gs::integers::<u8>().max_value(3)) {
        command.push_str(one_of(tc, &JOINS));
        command.push_str(one_of(tc, &PATHS));
    }
    Call {
        tool: one_of(tc, &TOOLS),
        targets,
        command,
        cwd: one_of(tc, &["/w", "/w/src", "/"]),
        scope: one_of(tc, &SCOPES),
    }
}

/// Whether the call reaches what row `h` claims: an edit on either side of it, a command at or under it.
fn reaches(call: &Call, h: &Held) -> bool {
    let claim = segments(&h.claim.path, call.cwd);
    if EDITORS.contains(&call.tool) {
        return call.targets.iter().any(|t| {
            let t = segments(t, call.cwd);
            t.starts_with(&claim) || claim.starts_with(&t)
        });
    }
    let ends_a_word = |c: char| c.is_whitespace() || "'\"`;|&<>()=:,".contains(c);
    call.command.contains(h.claim.path.trim_end_matches('/'))
        || call
            .command
            .split(ends_a_word)
            .filter(|w| !w.is_empty())
            .any(|w| segments(w, call.cwd).starts_with(&claim))
}

/// The rows the table says the verdict names, and whether it blocks: an edit names the first row hit by the first
/// target that hits one, a command names every row it reaches.
fn table(call: &Call, held: &[Held]) -> (bool, Vec<usize>) {
    let rows: Vec<usize> = (0..held.len())
        .filter(|&i| counts(&held[i], "alice", call.scope))
        .collect();
    if EDITORS.contains(&call.tool) {
        let first = call.targets.iter().find_map(|t| {
            let only = Call {
                targets: vec![t.clone()],
                command: String::new(),
                ..*call
            };
            rows.iter().copied().find(|&i| reaches(&only, &held[i]))
        });
        return (first.is_some(), first.into_iter().collect());
    }
    if call.tool != "Bash" || call.command.is_empty() {
        return (false, Vec::new());
    }
    let named = rows.into_iter().filter(|&i| reaches(call, &held[i]));
    (false, named.collect())
}

fn judged(call: &Call, held: &[Held]) -> ToolVerdict {
    judge_tool(
        &ToolCall {
            tool: call.tool,
            targets: &call.targets,
            command: &call.command,
            cwd: call.cwd,
        },
        &Asker {
            member: "alice",
            scope: call.scope,
            now: NOW,
        },
        held,
    )
}

#[hegel::test]
fn a_tool_call_is_judged_as_the_plain_table_says_and_other_claims_change_nothing(tc: TestCase) {
    let call = drawn_call(&tc);
    let held: Vec<Held> = (0..tc.draw(gs::integers::<usize>().max_value(5)))
        .map(|i| row(&tc, i))
        .collect();
    let verdict = judged(&call, &held);
    let (blocks, rows) = table(&call, &held);
    let text = match &verdict {
        ToolVerdict::Allow => {
            assert!(rows.is_empty(), "allowed, the table names rows {rows:?}");
            ""
        }
        ToolVerdict::Block(m) => {
            assert!(blocks, "blocked: {m}; the table names rows {rows:?}");
            m
        }
        ToolVerdict::Warn(m) => {
            assert!(!blocks && !rows.is_empty(), "warned: {m}; rows {rows:?}");
            m
        }
    };
    let named: Vec<usize> = (0..held.len())
        .filter(|i| text.contains(&format!("in room r{i} (")))
        .collect();
    assert_eq!(named, rows, "{verdict:?}");
    // the verdict, to the letter, does not depend on a claim that does not count for this caller or is not reached
    let relevant: Vec<Held> = held
        .iter()
        .filter(|h| counts(h, "alice", call.scope) && reaches(&call, h))
        .cloned()
        .collect();
    assert_eq!(judged(&call, &relevant), verdict);
}

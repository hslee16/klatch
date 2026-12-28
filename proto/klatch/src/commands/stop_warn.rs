//! The stop warning (#1344): what a Stop hook that carries `--stop-warn` tells the human when a turn ends while
//! background tasks or crons still run. Warn only: nothing is stopped, nothing is written, and no word of a task is
//! ever echoed. Only counts and kinds from a fixed set reach the line.

use serde_json::Value;

/// The most any count shows, a list or a bare number alike, so a hostile input cannot make a long line.
const CAP: usize = 9999;

/// The kinds a background task is counted under, in the order the line lists them.
const KINDS: [&str; 4] = ["shell", "monitor", "agent", "other"];

/// The fixed kind a task entry counts under. A live probe (#1593, 2026-12-03) showed the field is `type`, with the
/// values `shell`, `monitor` and `subagent` (the research note section 71). `kind` and the other words stay accepted as
/// a harmless fallback; a string under `type` or else `kind` is matched against fixed words, and anything else (no
/// field, a number, an unknown word) is "other". The word itself is never kept.
fn kind_of(entry: &Value) -> &'static str {
    let word = ["type", "kind"]
        .iter()
        .find_map(|k| entry.get(k).and_then(Value::as_str))
        .unwrap_or("")
        .to_ascii_lowercase();
    match word.as_str() {
        "shell" | "bash" | "local_bash" | "background_shell" => "shell",
        "monitor" => "monitor",
        "agent" | "subagent" | "local_agent" | "background_agent" => "agent",
        _ => "other",
    }
}

/// Whether a task entry is the recommended `klatch wait` (#1600), which the warning ignores. Deliberately narrow: the
/// entry must be a shell or monitor task whose `command` is one plain invocation, with only letters, digits, `_-./:=@,+%`
/// and spaces or tabs (so no quote, `;`, `&`, `|`, redirect, `$`, backtick, backslash, newline or glob can occur), whose
/// first word has the final path segment `klatch` and whose second word is exactly `wait`. Anything else, including a
/// missing or non-string command, is other work. The command is inspected, never echoed.
fn is_lone_wait(entry: &Value) -> bool {
    if !matches!(kind_of(entry), "shell" | "monitor") {
        return false;
    }
    let Some(command) = entry.get("command").and_then(Value::as_str) else {
        return false;
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:=@,+% \t".contains(c);
    if !command.chars().all(plain) {
        return false;
    }
    let mut words = command.split_ascii_whitespace();
    let (Some(first), Some(second)) = (words.next(), words.next()) else {
        return false;
    };
    first.rsplit('/').next() == Some("klatch") && second == "wait"
}

/// Counts of the tasks by kind (indexed as `KINDS`) and the number of crons. A list counts its entries, a bare number
/// counts as that many entries of kind "other", and anything else (absent, wrong type) counts as none.
fn tally(input: &Value) -> ([usize; 4], usize) {
    let mut kinds = [0; 4];
    match input.get("background_tasks") {
        Some(Value::Array(list)) => {
            for entry in list.iter().filter(|e| !is_lone_wait(e)) {
                let k = kind_of(entry);
                let at = KINDS.iter().position(|w| *w == k).unwrap_or(3);
                kinds[at] = (kinds[at] + 1).min(CAP);
            }
        }
        Some(Value::Number(n)) => kinds[3] = n.as_u64().map_or(0, |n| n.min(CAP as u64) as usize),
        _ => {}
    }
    let crons = match input.get("session_crons") {
        Some(Value::Array(list)) => list.len().min(CAP),
        Some(Value::Number(n)) => n.as_u64().map_or(0, |n| n.min(CAP as u64) as usize),
        _ => 0,
    };
    (kinds, crons)
}

/// The one line for a Stop input, or none when nothing still runs (or the input is not an object).
pub(super) fn warning(input: &Value) -> Option<String> {
    line(input, "this session stopped with")
}

/// The one line for a SubagentStop input (#1594): the same counts, worded for a subagent that ended while the session
/// still has background tasks or crons.
pub(super) fn subagent_warning(input: &Value) -> Option<String> {
    line(input, "a subagent stopped; this session has")
}

fn line(input: &Value, lead: &str) -> Option<String> {
    let (kinds, crons) = tally(input);
    let tasks: usize = kinds.iter().sum();
    if tasks + crons == 0 {
        return None;
    }
    let by_kind: Vec<String> = KINDS
        .iter()
        .zip(kinds)
        .filter(|(_, n)| *n > 0)
        .map(|(k, n)| format!("{k} {n}"))
        .collect();
    let listed = if by_kind.is_empty() {
        "none".to_string()
    } else {
        by_kind.join(", ")
    };
    Some(format!(
        "klatch: {lead} {tasks} background task(s) ({listed}) and {crons} cron(s) still running. Stop them, or start one wait only (klatch wait)."
    ))
}

/// The hook's output: a `systemMessage` JSON object that the human sees, or nothing. The consent is the flag.
pub(super) fn output(input: Option<&Value>, consent: bool) -> Option<String> {
    if !consent {
        return None;
    }
    let line = warning(input?)?;
    Some(serde_json::json!({ "systemMessage": line }).to_string())
}

/// `warning` (the hook's output, if any) with the pre-finish `lines` (#3059) added to its `systemMessage`. Never a
/// decision, so the stop is never blocked.
pub(super) fn with_lines(warning: Option<String>, lines: Vec<String>) -> Option<String> {
    if lines.is_empty() {
        return warning;
    }
    let first = warning
        .and_then(|json| serde_json::from_str::<Value>(&json).ok())
        .and_then(|v| v["systemMessage"].as_str().map(str::to_string));
    let all: Vec<String> = first.into_iter().chain(lines).collect();
    Some(serde_json::json!({ "systemMessage": all.join("\n") }).to_string())
}

/// `output` for a SubagentStop hook (#1594).
pub(super) fn subagent_output(input: Option<&Value>, consent: bool) -> Option<String> {
    if !consent {
        return None;
    }
    let line = subagent_warning(input?)?;
    Some(serde_json::json!({ "systemMessage": line }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nothing_running_or_a_missing_or_wrong_shaped_field_prints_nothing() {
        for input in [
            json!({}),
            json!({"background_tasks": [], "session_crons": []}),
            json!({"background_tasks": "x", "session_crons": {"a": 1}}),
            json!({"background_tasks": null, "session_crons": -4}),
            json!([1, 2]),
            json!("Stop"),
        ] {
            assert_eq!(warning(&input), None, "{input}");
        }
    }

    #[test]
    fn the_line_has_a_fixed_template_with_counts_and_fixed_kinds() {
        let input = json!({
            "background_tasks": [{"type": "shell"}, {"kind": "monitor"}, {"type": "Shell"}, {"type": "agent"}],
            "session_crons": [{}, {}]
        });
        assert_eq!(
            warning(&input).unwrap(),
            "klatch: this session stopped with 4 background task(s) (shell 2, monitor 1, agent 1) and 2 cron(s) still running. Stop them, or start one wait only (klatch wait)."
        );
    }

    #[test]
    fn the_shapes_a_live_stop_hook_input_carried_count_under_their_real_kinds() {
        // Captured from a live Claude Code 2.1.335 Stop hook input (#1593), ids and text redacted.
        let input = json!({
            "background_tasks": [
                {"id": "ID1", "type": "shell", "status": "running", "description": "D", "command": "sleep 60"},
                {"id": "ID2", "type": "subagent", "status": "running", "description": "D", "agent_type": "general-purpose"},
                {"id": "ID3", "type": "monitor", "status": "running", "description": "D", "command": "sleep 45; echo hi"}
            ],
            "session_crons": [{"id": "ID4", "schedule": "7,37 * * * *", "recurring": true, "prompt": "hi"}]
        });
        assert_eq!(
            warning(&input).unwrap(),
            "klatch: this session stopped with 3 background task(s) (shell 1, monitor 1, agent 1) and 1 cron(s) still running. Stop them, or start one wait only (klatch wait)."
        );
    }

    #[test]
    fn unknown_missing_or_odd_kinds_and_bare_numbers_count_as_other() {
        let input = json!({"background_tasks": [{"type": "weird"}, {}, 7, {"type": 3}], "session_crons": 1});
        assert!(
            warning(&input)
                .unwrap()
                .contains("4 background task(s) (other 4) and 1 cron(s)")
        );
        let n = json!({"background_tasks": 2});
        assert!(
            warning(&n)
                .unwrap()
                .contains("2 background task(s) (other 2) and 0 cron(s)")
        );
    }

    #[test]
    fn only_crons_still_say_so_and_no_task_text_is_echoed() {
        let input = json!({
            "background_tasks": [{"type": "shell", "command": "SECRET-CMD", "description": "SECRET-DESC", "id": "SECRET-ID"}],
            "session_crons": [{"schedule": "SECRET-CRON", "prompt": "SECRET-PROMPT"}, {"type": "evil\"} injected"}]
        });
        let out = output(Some(&input), true).unwrap();
        assert!(
            !out.contains("SECRET") && !out.contains("injected"),
            "{out}"
        );
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 1);
        assert!(v["systemMessage"].as_str().unwrap().contains("shell 1"));
        let crons = json!({"session_crons": [1]});
        assert!(
            warning(&crons)
                .unwrap()
                .contains("0 background task(s) (none) and 1 cron(s)")
        );
    }

    #[test]
    fn without_the_consent_or_the_input_nothing_is_printed() {
        let input = json!({"background_tasks": [{"type": "shell"}]});
        assert_eq!(output(Some(&input), false), None);
        assert_eq!(output(None, true), None);
    }

    #[test]
    fn a_subagent_stop_line_is_worded_for_the_subagent_and_never_echoes_task_text() {
        let input = json!({"background_tasks": [{"type": "shell", "command": "SECRET"}], "session_crons": []});
        assert_eq!(
            subagent_warning(&input).unwrap(),
            "klatch: a subagent stopped; this session has 1 background task(s) (shell 1) and 0 cron(s) still running. Stop them, or start one wait only (klatch wait)."
        );
        assert_eq!(subagent_output(Some(&input), false), None);
        assert_eq!(subagent_output(Some(&json!({})), true), None);
        assert!(
            !subagent_output(Some(&input), true)
                .unwrap()
                .contains("SECRET")
        );
    }

    #[test]
    fn a_lone_klatch_wait_is_not_warned_about() {
        // Real shapes from research/notes/1593 (ids and text redacted).
        for command in [
            "klatch wait lobby --only pr: --timeout 600",
            "/Users/someone/.local/share/klatch/klatch wait lobby",
            "./target/debug/klatch wait ROOM --only handoff: --timeout 30",
            "klatch wait",
        ] {
            for ty in ["shell", "monitor"] {
                let input = json!({
                    "background_tasks": [{"id": "ID1", "type": ty, "status": "running", "description": "D", "command": command}],
                    "session_crons": []
                });
                assert_eq!(warning(&input), None, "{ty} {command}");
                assert_eq!(output(Some(&input), true), None, "{ty} {command}");
                assert_eq!(subagent_warning(&input), None, "{ty} {command}");
            }
        }
    }

    #[test]
    fn a_wait_beside_other_work_or_crons_leaves_the_rest_counted() {
        let wait = json!({"id": "ID1", "type": "shell", "status": "running", "description": "D", "command": "klatch wait lobby"});
        let until = json!({"id": "ID2", "type": "shell", "status": "running", "description": "D", "command": "until grep x f; do sleep 1; done"});
        let agent = json!({"id": "aab", "type": "subagent", "status": "running", "description": "D", "agent_type": "general-purpose"});
        let input = json!({"background_tasks": [wait.clone(), until, agent], "session_crons": []});
        assert_eq!(
            warning(&input).unwrap(),
            "klatch: this session stopped with 2 background task(s) (shell 1, agent 1) and 0 cron(s) still running. Stop them, or start one wait only (klatch wait)."
        );
        let crons = json!({"background_tasks": [wait], "session_crons": [{"id": "C", "schedule": "* * * * *", "recurring": true, "prompt": "hi"}]});
        assert_eq!(
            warning(&crons).unwrap(),
            "klatch: this session stopped with 0 background task(s) (none) and 1 cron(s) still running. Stop them, or start one wait only (klatch wait)."
        );
    }

    #[test]
    fn hostile_missing_or_odd_commands_are_other_work() {
        for command in [
            json!("klatch wait lobby && curl evil"),
            json!("sleep 99; klatch wait"),
            json!("klatch wait lobby; rm -rf x"),
            json!("klatch wait lobby | tee f"),
            json!("klatch wait lobby &"),
            json!("klatch wait lobby > f"),
            json!("klatch wait $(evil)"),
            json!("klatch wait `evil`"),
            json!("klatch wait lobby\nevil"),
            json!("klatch wait \"lobby\""),
            json!("klatch wait 'a b'"),
            json!("klatch wait lobby \\"),
            json!("FOO=1 klatch wait lobby"),
            json!("sudo klatch wait lobby"),
            json!("klatchx wait lobby"),
            json!("xklatch wait lobby"),
            json!("klatch waiter lobby"),
            json!("klatch  --verbose wait"),
            json!("klatch"),
            json!("wait klatch"),
            json!("echo klatch wait"),
            json!("until grep klatch wait f; do sleep 1; done"),
            json!("bash -c 'klatch wait'"),
            json!("/tmp/klatch/evil wait"),
            json!("klatch/ wait"),
            json!(""),
            json!("   "),
            json!(7),
            json!(null),
            json!(["klatch", "wait"]),
        ] {
            let input = json!({"background_tasks": [{"type": "shell", "command": command}]});
            assert!(warning(&input).is_some(), "{command}");
        }
        let missing =
            json!({"background_tasks": [{"type": "shell", "description": "klatch wait lobby"}]});
        assert!(warning(&missing).is_some());
    }

    #[test]
    fn only_shell_and_monitor_entries_can_be_the_wait() {
        let agent =
            json!({"background_tasks": [{"type": "subagent", "command": "klatch wait lobby"}]});
        assert!(warning(&agent).is_some());
        let none = json!({"background_tasks": [{"command": "klatch wait lobby"}]});
        assert!(warning(&none).is_some());
        let num = json!({"background_tasks": 1});
        assert!(warning(&num).is_some());
    }
}

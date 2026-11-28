//! #1805: the Codex hook findings name `hooks.json`, `config.toml` and the project in the lines `klatch doctor` prints;
//! the Codex home comes from `CODEX_HOME` and the project from the working directory, so each is escaped. The trust key
//! Codex records is a raw path and is matched, never printed, so it stays as it is.

use super::*;
use crate::path_echo_fixture::{Scratch, clean};
use serde_json::json;

const CMD: &str = "/opt/klatch/klatch --discover hook --event SessionStart";

fn hooks_json() -> Value {
    json!({"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": CMD, "timeout": 30}]}]}})
}

fn text(found: &[Finding]) -> String {
    found
        .iter()
        .map(|f| f.line.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), text).unwrap();
}

/// The `config.toml` that trusts the hook of `file` at its current definition.
fn trusting(file: &Path) -> String {
    let events = events_of_json(&hooks_json());
    let group = &events[0].1[0];
    let hash = trust_hash("SessionStart", group, &group.handlers[0]);
    format!(
        "[hooks.state.\"{}:session_start:0:0\"]\ntrusted_hash = \"{hash}\"\n",
        file.display()
    )
}

#[test]
fn a_hook_that_codex_will_skip_names_the_file_escaped() {
    let s = Scratch::new("codex-skip");
    let home = s.nasty();
    write(&home, "hooks.json", &hooks_json().to_string());
    let found = hook_findings(&home, None);
    assert_eq!(found.len(), 1);
    assert!(!found[0].ok);
    clean(&text(&found));
}

#[test]
fn a_trusted_hook_names_the_file_and_the_config_escaped() {
    let s = Scratch::new("codex-ok");
    let home = s.nasty();
    write(&home, "hooks.json", &hooks_json().to_string());
    write(&home, "config.toml", &trusting(&home.join("hooks.json")));
    let found = hook_findings(&home, None);
    assert!(found.iter().all(|f| f.ok), "{}", text(&found));
    clean(&text(&found));
    assert!(
        text(&found)
            .matches(crate::path_echo_fixture::ESCAPED)
            .count()
            >= 2
    );
}

#[test]
fn a_hooks_file_that_is_not_json_is_named_escaped() {
    let s = Scratch::new("codex-bad");
    let home = s.nasty();
    write(&home, "hooks.json", "{ nope");
    clean(&text(&hook_findings(&home, None)));
}

#[test]
fn inline_hooks_in_the_config_name_it_escaped() {
    let s = Scratch::new("codex-inline");
    let home = s.nasty();
    let cfg = format!(
        "[[hooks.SessionStart]]\n[[hooks.SessionStart.hooks]]\ntype = \"command\"\ncommand = \"{CMD}\"\ntimeout = 30\n"
    );
    write(&home, "config.toml", &cfg);
    clean(&text(&hook_findings(&home, None)));
}

#[test]
fn a_project_that_is_not_trusted_names_the_file_and_the_config_escaped() {
    let s = Scratch::new("codex-project");
    let project = s.nasty();
    write(
        &project.join(".codex"),
        "hooks.json",
        &hooks_json().to_string(),
    );
    let home = s.0.join("home").join(crate::path_echo_fixture::NASTY);
    write(&home, "config.toml", "");
    let out = text(&hook_findings(&home, Some(&project)));
    assert!(
        out.matches(crate::path_echo_fixture::ESCAPED).count() >= 2,
        "{out}"
    );
    assert!(out.contains("not recorded as trusted"), "{out}");
    clean(&out);
}

#[test]
fn a_trusted_project_names_the_file_escaped() {
    let s = Scratch::new("codex-project-ok");
    let project = s.nasty();
    write(
        &project.join(".codex"),
        "hooks.json",
        &hooks_json().to_string(),
    );
    let home = s.0.join("home");
    let cfg = format!(
        "[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
        project.display()
    );
    write(&home, "config.toml", &cfg);
    let out = text(&hook_findings(&home, Some(&project)));
    assert!(!out.contains("not recorded as trusted"), "{out}");
    clean(&out);
}

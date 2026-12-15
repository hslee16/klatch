use super::*;

/// Said before the diff of a user-scope write (#1416): that entry reaches sessions with nothing to do with klatch.
const USER_SCOPE_WORDS: &str = "User scope: every Claude Code session you start, in any directory, will run klatch hooks. Nothing is written until you say yes; `klatch init --uninstall` removes them again.";

/// A line when a scope this run does not write already holds klatch hooks (#1416): both would run, so the member sees
/// a repeated digest. Read only; a file that cannot be read says nothing here (the plan reads the files it writes).
fn other_scope_note(scope: Scope, places: &Places) -> Option<String> {
    let other = match scope {
        Scope::Project => Scope::User,
        Scope::User => Scope::Project,
        Scope::Both => return None,
    };
    let (label, path) = targets(other, places)
        .ok()
        .and_then(|t| t.into_iter().next())?;
    let has_ours = read_settings(&path)
        .ok()
        .flatten()
        .and_then(|v| v.get("hooks").and_then(Value::as_object).cloned())
        .is_some_and(|events| {
            events
                .values()
                .filter_map(Value::as_array)
                .flatten()
                .any(|m| {
                    m.get("hooks")
                        .and_then(Value::as_array)
                        .is_some_and(|hs| hs.iter().any(is_ours))
                })
        });
    has_ours.then(|| {
        format!(
            "Note: {} already has klatch hooks ({label}); with both in place the hooks run twice in a session here. Use `klatch init --uninstall` to remove one.",
            shown_path(&path)
        )
    })
}

/// What a run says before its diffs: the plain words for a user-scope write, and the other-scope note.
pub(super) fn announce(scope: Scope, places: &Places, io: &mut Io) -> anyhow::Result<()> {
    if matches!(scope, Scope::User | Scope::Both) {
        writeln!(io.out, "{USER_SCOPE_WORDS}")?;
    }
    if let Some(note) = other_scope_note(scope, places) {
        writeln!(io.out, "{note}")?;
    }
    Ok(())
}

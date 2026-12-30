//! Taking klatch's hooks out of settings (`init --uninstall`), split from `mod.rs` to keep it under the line cap.

use super::*;

/// Remove every klatch hook from a settings value. Every other hook, and every other setting, stays as it was; an
/// event klatch emptied is dropped, and so is `hooks` itself if klatch emptied it.
pub fn remove_hooks(settings: &mut Value) -> Result<(), String> {
    let Some(hooks) = settings.get_mut("hooks") else {
        return Ok(());
    };
    let map = hooks.as_object_mut().ok_or("\"hooks\" is not an object")?;
    let emptied: Vec<String> = map
        .iter_mut()
        .filter_map(|(event, list)| {
            let list = list.as_array_mut()?;
            strip_klatch(list).then(|| event.clone())
        })
        .collect();
    for event in &emptied {
        map.remove(event);
    }
    let klatch_emptied_hooks = !emptied.is_empty() && map.is_empty();
    if klatch_emptied_hooks && let Some(obj) = settings.as_object_mut() {
        obj.remove("hooks");
    }
    Ok(())
}

/// Take klatch's entries out of an event's list; whether that left a list that had entries with none.
fn strip_klatch(list: &mut Vec<Value>) -> bool {
    let had_entries = !list.is_empty();
    sync_owned(list, "", false, is_ours);
    sync_owned(list, "", false, is_wake);
    sync_owned(list, "", false, is_wake_inbox);
    sync_owned(list, "", false, is_ensure);
    had_entries && list.is_empty()
}

fn plan_removal(label: &'static str, path: PathBuf) -> anyhow::Result<Removal> {
    let existing = read_settings(&path)?;
    let change = match existing {
        None => None,
        Some(old) => {
            let mut new = old.clone();
            remove_hooks(&mut new)
                .map_err(|e| anyhow::anyhow!("{}: {e}; nothing was written", shown_path(&path)))?;
            (new != old).then_some((old, new))
        }
    };
    Ok(Removal {
        label,
        path,
        change,
    })
}

/// `init --uninstall`: ask the scope, read every file first, then show each diff and remove on a yes.
pub(super) fn uninstall(options: &Options, io: &mut Io, places: &Places) -> anyhow::Result<()> {
    let scope = io.choose_scope(options)?;
    remove_from(options.yes, io, targets(scope, places)?)?;
    reply_note::remove_note(scope, options.yes, places.project_dir, io)
}

/// Read every file first, then show each diff and remove klatch's hooks on a yes (or `yes`).
pub(crate) fn remove_from(
    yes: bool,
    io: &mut Io,
    files: Vec<(&'static str, PathBuf)>,
) -> anyhow::Result<()> {
    let removals = files
        .into_iter()
        .map(|(label, path)| plan_removal(label, path))
        .collect::<anyhow::Result<Vec<_>>>()?;
    for Removal {
        label,
        path,
        change,
    } in removals
    {
        let Some((old, new)) = change else {
            writeln!(io.out, "{} ({label}): nothing to remove", shown_path(&path))?;
            continue;
        };
        writeln!(io.out, "{} ({label}):", shown_path(&path))?;
        let empty = is_empty_object(&new);
        let old_value = Some(old.clone());
        let (old, new) = (
            serde_json::to_string_pretty(&old)?,
            serde_json::to_string_pretty(&new)?,
        );
        let colour = io.fancy && crate::init::colour();
        write!(io.out, "{}", paint_diff(&settings_diff(&old, &new), colour))?;
        if !yes
            && !io.ask(
                &format!("Remove klatch's hooks from {}?", shown_path(&path)),
                false,
            )?
        {
            writeln!(io.out, "skipped {}", shown_path(&path))?;
            continue;
        }
        if empty && !is_symlink(&path) {
            ensure_unchanged(&path, &old_value)?;
            delete_empty_settings(&path, io)?;
        } else {
            write_settings(&path, &old_value, &new, io)?;
        }
    }
    writeln!(
        io.out,
        "Your rooms, messages and keys are not touched; see UNINSTALL.md to remove them."
    )?;
    Ok(())
}

/// Whether removing klatch's hooks left a file with no key at all (#2147): nothing of the user's is in it.
fn is_empty_object(v: &Value) -> bool {
    v.as_object().is_some_and(serde_json::Map::is_empty)
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Delete a settings file whose only content was klatch's hooks. `init` does not record which files it created, so
/// the rule is on the result: exactly `{}`. A file with any other key is written back without klatch's entries, never
/// deleted. A symlinked file is not deleted, so a dotfile manager's link keeps pointing at something.
fn delete_empty_settings(path: &Path, io: &mut Io) -> anyhow::Result<()> {
    std::fs::remove_file(path).with_context(|| format!("deleting {}", shown_path(path)))?;
    writeln!(
        io.out,
        "deleted {} (nothing else was in it)",
        shown_path(path)
    )?;
    Ok(())
}

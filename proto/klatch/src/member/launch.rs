//! The base name a session gets from how it was launched (#3453): the name a person typed with `claude --name`, else,
//! when no name is typed at all, the repository's directory name. Only for the Claude Code sessions that are numbered
//! (#3492); what cannot be shown to be one keeps the name it would have had. A name an SDK program gave its session is
//! not one a person typed, so a set `KLATCH_NAME` wins over it.

use crate::domain::{numbered_of, valid_name, valid_session_id};
use crate::store::Store;
use anyhow::Result;
use std::path::Path;

/// Room for `-8` and a few characters to spare under the member name limit.
const MAX_BASE: usize = 32;

/// The base to use for `session` in place of the typed `env` name (`KLATCH_NAME`). `record` is whether this call may
/// decide it (a hook or the channel server); a command only follows what was decided. A name typed on one command
/// differs from the session's own and is left alone.
pub(super) fn over_typed(
    store: &dyn Store,
    session: &str,
    env: &str,
    record: bool,
) -> Result<Option<String>> {
    if !valid_session_id(session) {
        return Ok(None);
    }
    let key = format!("launch:{session}");
    if let Some(kept) = store.policy_get(&key)? {
        let kept = kept.split_once('\n').filter(|(_, was)| *was == env);
        return Ok(kept.map(|(base, _)| base.to_string()));
    }
    if !record {
        return Ok(None);
    }
    let Some(name) = interactive(session).and_then(|s| s.typed_name) else {
        return Ok(None);
    };
    let named_before = store
        .member_of_session(session)?
        .is_some_and(|m| !numbered_of(&name, &m));
    if name == env || !valid_name(&name) || named_before {
        return Ok(None);
    }
    store.policy_set(&key, Some(&format!("{name}\n{env}")), super::now())?;
    Ok(Some(name))
}

/// The base for `session` when no name is typed. A session that already has a name outside these keeps it. At its end
/// the seat it holds is the answer, whatever the registry still says.
pub(super) fn untyped(
    store: &dyn Store,
    session: &str,
    cwd: Option<&str>,
    ending: bool,
) -> Result<Option<String>> {
    if !valid_session_id(session) {
        return Ok(None);
    }
    let member = store.member_of_session(session)?;
    if ending {
        let Some(member) = member else {
            return Ok(None);
        };
        let held = store
            .seat_record(&member)?
            .is_some_and(|s| s.holder == session);
        return Ok(held.then_some(member));
    }
    let Some(shown) = interactive(session) else {
        return Ok(None);
    };
    let typed = shown.typed_name.filter(|n| valid_name(n));
    let dir = || repository_name(cwd.unwrap_or(&shown.cwd));
    Ok(match member {
        None => typed.or_else(dir),
        Some(m) => [typed, dir()]
            .into_iter()
            .flatten()
            .find(|base| numbered_of(base, &m)),
    })
}

fn interactive(session: &str) -> Option<crate::harness::Interactive> {
    super::registry_and_domain().and_then(|(registry, _)| registry.interactive(session))
}

/// The name of the repository `cwd` is in, as a member name. `None` outside a repository, and for one that is the home
/// directory itself: its name is the user's.
fn repository_name(cwd: &str) -> Option<String> {
    let home = std::env::var_os("HOME");
    let root = Path::new(cwd)
        .ancestors()
        .find(|d| d.join(".git").exists())?;
    if home.is_some_and(|h| Path::new(&h) == root) {
        return None;
    }
    let clean: String = root
        .file_name()?
        .to_str()?
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                true => c,
                false => '-',
            },
        )
        .collect();
    let name: String = clean
        .trim_matches(['-', '.'])
        .chars()
        .take(MAX_BASE)
        .collect();
    valid_name(&name).then_some(name)
}

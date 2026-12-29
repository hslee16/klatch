//! Who is calling: the evidence the process has about its caller (a typed name, or the coding-agent session found
//! above it), the stable member name each session keeps, and the principal the gateway acts for.

use super::hook_input::{HookInput, Unreadable, stdin_input};
use super::{Call, Who, now};
use crate::domain::Principal;
use crate::gateway::{Identity, LocalIdentity, PeerEvidence};
use crate::harness::{
    Found, FsRegistry, Miss, PsTable, find_parent, find_session, unregistered_agent_below,
};
use crate::store::SqliteStore;
use crate::store::areas::*;
use anyhow::{Result, bail};
use std::path::PathBuf;

pub(crate) type Finder<'a> = &'a dyn Fn() -> Result<Found, Miss>;

/// What the process knows about its caller. A name the user gave (flag or environment) wins and the registry
/// is not consulted; otherwise, when discovery was asked for, the session found above this process. A miss is
/// explained in the returned notice and falls back to no evidence, so the identity says how to give a name.
pub(crate) fn gather_evidence(
    declared: Option<String>,
    find: Option<Finder<'_>>,
) -> (PeerEvidence, Option<String>) {
    if let Some(name) = declared {
        return (PeerEvidence::DeclaredName(name), None);
    }
    let Some(find) = find else {
        return (PeerEvidence::None, None);
    };
    match find() {
        Ok(f) => (
            PeerEvidence::Session {
                session_id: f.session_id,
                name: f.name,
            },
            None,
        ),
        Err(Miss::NoSession) => (
            PeerEvidence::None,
            Some(
                "no running session was found above this process; falling back to a typed name"
                    .into(),
            ),
        ),
        Err(Miss::TableUnreadable) => (
            PeerEvidence::None,
            Some(
                "the process table could not be read (is ps available?); falling back to a typed name"
                    .into(),
            ),
        ),
        Err(Miss::Stale(why)) => (
            PeerEvidence::None,
            Some(format!(
                "a registry record was found above this process but is stale ({why:?}); falling back to a typed name"
            )),
        ),
    }
}

/// The caller of a hook, from what Claude Code says it started the hook for. `stdin_session` is the session id on
/// the hook's standard input; `found` is what the walk up the process tree reached; `remembered` is the member
/// the store has for a session id. A record whose session id is not the one the hook was started for belongs to
/// another session (the parent that started this one, say) and is never used (ticket #284).
pub(crate) fn hook_evidence(
    stdin_session: Option<&str>,
    found: Result<Found, Miss>,
    remembered: &dyn Fn(&str) -> Option<String>,
) -> (PeerEvidence, Option<String>) {
    let Some(sid) = stdin_session else {
        return gather_evidence(None, Some(&move || found.clone()));
    };
    if let Ok(f) = found
        .as_ref()
        .map_err(|_| ())
        .and_then(|f| match f.session_id == sid {
            true => Ok(f),
            false => Err(()),
        })
    {
        let evidence = PeerEvidence::Session {
            session_id: f.session_id.clone(),
            name: f.name.clone(),
        };
        return (evidence, None);
    }
    match remembered(sid) {
        Some(member) => (PeerEvidence::DeclaredName(member), None),
        None => (PeerEvidence::None, Some(unknown_session(found.is_ok()))),
    }
}

/// Why a hook cannot say which session it was started for.
fn unknown_session(another_session_found: bool) -> String {
    if another_session_found {
        "the session above this process is not the session this hook was started for; not acting as it"
    } else {
        "no record of the session this hook was started for; falling back to a typed name"
    }
    .to_string()
}

/// The longest member name (`valid_name`), and how many characters of a session id a suffix may use.
const MAX_MEMBER_LEN: usize = 40;
const MAX_ID_SUFFIX: usize = 32;

/// The member a harness session is. The first name a session gets is kept for its whole life (a rename in the
/// harness does not make a new member), and two different sessions never share a member name: when the name is
/// already held by another session, a few characters of the session id are added (ticket #170). Two sessions may start
/// at once, so a session with no name yet is looked up, named and noted in one write transaction (#2348); a session
/// that has its name only reads it and takes no lock.
pub(crate) fn ensure_session_member(
    store: &dyn Store,
    session_id: &str,
    name: Option<&str>,
    now: i64,
) -> Result<String> {
    if let Some(member) = store.member_of_session(session_id)? {
        return Ok(member);
    }
    let evidence = PeerEvidence::Session {
        session_id: session_id.into(),
        name: name.map(String::from),
    };
    let base = LocalIdentity.resolve(&evidence)?.member;
    let mut member = String::new();
    store.atomically(&mut || {
        member = name_session(store, session_id, &base, now)?;
        Ok(())
    })?;
    Ok(member)
}

/// The naming step of `ensure_session_member`, run under the store's write lock: the name that is free when it is
/// chosen is still free when it is noted.
fn name_session(
    store: &dyn Store,
    session_id: &str,
    base: &str,
    now: i64,
) -> crate::domain::Result<String> {
    // another process of this session may have named it while this one waited for the lock
    if let Some(member) = store.member_of_session(session_id)? {
        return Ok(member);
    }
    let held_by_another = |m: &str| -> crate::domain::Result<bool> {
        Ok(store
            .session_of_member(m)?
            .is_some_and(|other| other != session_id))
    };
    let mut member = base.to_string();
    if held_by_another(&member)? {
        let id: String = session_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .take(MAX_ID_SUFFIX)
            .collect();
        let named = |suffix: &str| {
            let stem: String = base
                .chars()
                .take(MAX_MEMBER_LEN.saturating_sub(1 + suffix.len()))
                .collect();
            format!("{stem}-{suffix}")
        };
        member = named(&id.chars().take(4).collect::<String>());
        let mut more = 4;
        while held_by_another(&member)? && more < id.len() {
            more += 1;
            member = named(&id.chars().take(more).collect::<String>());
        }
        // The id has no more characters to give (it is short, or equal to another id once reduced to letters and
        // digits): count up, so two sessions still never share a name (#767).
        let mut count = 1;
        while held_by_another(&member)? {
            count += 1;
            member = named(&format!("{id}-{count}"));
        }
    }
    store.note_session(session_id, &member, now)?;
    Ok(member)
}

/// The session id in a hook's input, when it is text.
fn session_id_of(v: &serde_json::Value) -> Option<String> {
    v.get("session_id")?.as_str().map(String::from)
}

/// A Codex session as klatch sees it: the evidence and the directory it works in.
pub(crate) struct CodexSession {
    /// The plain session id (the hook's, else a command's `CODEX_SESSION_ID` or `CODEX_THREAD_ID`): data that names the member, never evidence of a harness.
    id: String,
    evidence: PeerEvidence,
    cwd: Option<String>,
}

/// Whether to walk up the process tree: asked for, and nothing else already says who is calling. A hook whose input
/// could not be read and names no session never walks: the session above it may not be the one it is for (#2384).
fn walk_wanted(
    declared: &Option<String>,
    discover: bool,
    codex: &Option<CodexSession>,
    nameless: bool,
) -> bool {
    declared.is_none() && discover && codex.is_none() && !nameless
}

/// Whether this is a hook whose input could not be read and gave no session id.
fn nameless(input: &HookInput) -> bool {
    input.unreadable.is_some() && input.value.as_ref().and_then(session_id_of).is_none()
}

/// The directory a session started in: the registry record's, else the Codex hook's.
fn session_dir_of(session: Option<&Found>, codex: Option<&CodexSession>) -> Option<String> {
    session
        .map(|f| f.cwd.clone())
        .or_else(|| codex.and_then(|c| c.cwd.clone()))
}

/// The Codex session behind this call when `--codex` was given and no name was typed; a typed name always wins.
fn codex_for(who: &Who, named: bool, is_hook: bool, input: &HookInput) -> Option<CodexSession> {
    // an unreadable input that names no session is not filled in from the inherited thread id either (#2384)
    if named || !who.codex || nameless(input) {
        return None;
    }
    // a command in a subagent thread has its own thread id and the session id the hooks receive (#2745). A hook
    // takes neither from a session id in the environment: that is not one Codex set for the hook
    let session = (!is_hook)
        .then(|| std::env::var("CODEX_SESSION_ID").ok())
        .flatten()
        .filter(|id| plain_id(id).is_some());
    let thread = session.or_else(|| std::env::var("CODEX_THREAD_ID").ok());
    codex_session(is_hook, input.value.as_ref(), thread)
}

/// A session or thread id is a store key and part of a member name, so it is plain: letters, digits, `-` and `_`.
fn plain_id(id: &str) -> Option<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (!id.is_empty() && id.len() <= 128 && id.chars().all(plain)).then_some(id)
}

/// The member name a Codex session starts with: `codex-` and the name of its working directory, as a valid name.
fn codex_member_base(cwd: Option<&str>) -> String {
    let dir = cwd
        .and_then(|c| std::path::Path::new(c).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let clean: String = dir
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                true => c,
                false => '-',
            },
        )
        .collect();
    let name = match clean.trim_matches('-') {
        "" => "codex".to_string(),
        dir => format!("codex-{dir}"),
    };
    name.chars().take(MAX_MEMBER_LEN).collect()
}

/// The Codex session behind a call (#341, RESEARCH-NOTES 37): for a hook, the `session_id` and `cwd` on standard
/// input, else `CODEX_THREAD_ID`; for a command the agent runs, `CODEX_SESSION_ID` (the root thread's and every
/// subagent's, #2745), else `CODEX_THREAD_ID` for a Codex that does not set it, and the working directory. `None`
/// when there is no usable id (an id with anything but letters, digits, `-` and `_` is ignored). The id is the
/// same across `exec resume`, so a resumed session is the same member; `ensure_session_member` keeps the first name.
fn codex_session(
    is_hook: bool,
    stdin: Option<&serde_json::Value>,
    thread: Option<String>,
) -> Option<CodexSession> {
    let from_hook = stdin.filter(|_| is_hook);
    let id = from_hook.and_then(session_id_of).or(thread)?;
    let id = plain_id(&id)?.to_string();
    let cwd = from_hook
        .and_then(|v| v.get("cwd")?.as_str().map(String::from))
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        });
    Some(CodexSession {
        id: id.clone(),
        evidence: PeerEvidence::Session {
            session_id: id,
            name: Some(codex_member_base(cwd.as_deref())),
        },
        cwd,
    })
}

/// Look for the session above this process, using the real process table and the harness registry
/// (`$HOME/.claude/sessions`). Reads nothing but the registry's .json files and never the environment.
pub fn discover_session() -> Result<Found, Miss> {
    let Some((registry, domain)) = registry_and_domain() else {
        return Err(Miss::NoSession);
    };
    find_session(std::process::id(), &PsTable, &registry, domain)
}

/// Whether process `pid` runs inside a Claude Code session the walk up the process tree verifies (#877): the same test
/// `runs_claude_code` makes for a command, applied to a daemon peer's pid (#1096). The pid is the kernel's word for who
/// is on the socket, not anything the peer sent. Any doubt (no home, an unreadable table, a stale record, no session)
/// is `false`, the generic floor.
pub fn peer_runs_claude_code(pid: u32) -> bool {
    registry_and_domain()
        .is_some_and(|(registry, domain)| find_session(pid, &PsTable, &registry, domain).is_ok())
}

/// The harness registry under `$HOME` and the pid domain of this machine, if there is a home.
pub fn registry_and_domain() -> Option<(FsRegistry, &'static str)> {
    let home = std::env::var_os("HOME")?;
    let registry = FsRegistry {
        dir: PathBuf::from(home).join(".claude").join("sessions"),
    };
    Some((registry, crate::harness::this_pid_domain()))
}

/// The session above `session`, with the real process table and registry.
fn discover_parent(session: &Found) -> Option<Found> {
    let (registry, domain) = registry_and_domain()?;
    find_parent(session, &PsTable, &registry, domain)
}

/// The pid of the subagent this process runs in: a coding-agent process below the session found with no record of its
/// own (#503), with the real process table. `None` for the session itself and for a nested session that has a record
/// of its own (it is its own member).
fn discover_child(session: &Found) -> Option<u32> {
    unregistered_agent_below(std::process::id(), session, &PsTable)
}

/// Why a subagent may not take the session's member name. Under --discover it would be the session's member: one
/// name, one cursor and one author for every sibling, so siblings hide each other's posts and a reader that is not
/// the parent eats the parent's unread mail (#495, #500, #503). Even a read is refused for that reason.
fn refuse_child(session: &Found, child: u32) -> anyhow::Error {
    let who = session.name.as_deref().unwrap_or(&session.session_id);
    anyhow::anyhow!(
        "this process runs inside a subagent (a coding-agent process, pid {child}, below the session {who:?}), and \
         --discover would make it that session's member, sharing one name and one cursor with the session and every \
         other subagent. Set KLATCH_NAME to a name for this subagent (for example KLATCH_NAME=<task>-1) and run the \
         command again"
    )
}

/// The member of a session, named and remembered if it had none (it may never have run klatch itself).
fn member_of(store: &SqliteStore, session: &Found) -> Option<String> {
    ensure_session_member(store, &session.session_id, session.name.as_deref(), now()).ok()
}

/// What to note about the caller's parent: `None` when it was already looked for, else `Some(parent)` where the
/// parent is the member of the session above the caller's, or `None` for a caller with no session above it. A walk
/// up the process tree is made once per member, and a top level session records that it has no parent.
pub(crate) fn pending_parent(store: &SqliteStore, caller: &Caller) -> Option<Option<String>> {
    let session = caller.session.as_ref()?;
    if store
        .parent_of(&caller.principal.member)
        .ok()
        .flatten()
        .is_some()
    {
        return None;
    }
    Some(discover_parent(session).and_then(|p| member_of(store, &p)))
}

/// The caller, decided by the identity from what the transport knows. The CLI knows only a typed name (a
/// flag or the environment), which proves nothing, so with `DeclaredName` the caller is unattributed.
pub(crate) fn resolve_principal(
    identity: &dyn Identity,
    evidence: &PeerEvidence,
) -> Result<Principal> {
    Ok(identity.resolve(evidence)?)
}

/// The caller of this process: who it acts as, where its session started and the session id a hook was given.
pub struct Caller {
    pub principal: Principal,
    /// The coding-agent session found above this process, when there is one.
    pub session: Option<Found>,
    pub session_dir: Option<String>,
    pub stdin_session: Option<String>,
    /// The whole input of a hook, for events that carry more than the session (a tool call). When it could not be read,
    /// only its top-level ids.
    pub stdin: Option<serde_json::Value>,
    /// Why the hook's input could not be read, when it could not (#2384).
    pub unreadable_input: Option<Unreadable>,
    /// The caller is a Claude Code session the walk up the process tree verified (#877); see `runs_claude_code`.
    pub claude_code: bool,
    /// The id of the Codex session behind this call (#884). It names the member and nothing more: whether the process
    /// tree verifies it is asked only where a join is judged (`member::codex_harness`).
    pub codex_session: Option<String>,
}

/// Whether the evidence shows a Claude Code session, the only harness klatch can verify today (#877). It is the session
/// the walk found above this process: a live process whose program is `claude` with a registry record whose pid and
/// start time match, and for a hook the record of the very session the hook was started for. Nothing the caller
/// sends counts: a typed name, a session remembered by id, a key bundle (which proves a member and says nothing of
/// its harness) and Codex (a thread id, not a verified process; no registry record exists for it, #64, #884) all fail closed to the generic floor. This is
/// same-user evidence, as the registry is: it keeps an honest session from being mislabelled, and does not stop a
/// process of the same user that forges the registry.
pub(crate) fn runs_claude_code(evidence: &PeerEvidence, codex: bool) -> bool {
    !codex && matches!(evidence, PeerEvidence::Session { .. })
}

/// The name the caller typed, else the environment's `KLATCH_NAME`.
fn declared_name(who: &Who) -> Option<String> {
    who.as_member
        .clone()
        .or_else(|| std::env::var("KLATCH_NAME").ok())
}

/// Whether discovery of the session was asked for, by flag or by `KLATCH_DISCOVER=1`.
fn discover_asked(who: &Who) -> bool {
    who.discover || std::env::var("KLATCH_DISCOVER").is_ok_and(|v| v == "1")
}

/// Whether `who` carries a name or discovery of its own, which an ssh key forbids.
fn names_itself(who: &Who) -> bool {
    who.as_member.is_some() || who.discover || who.codex
}

/// Who is calling: the typed name if there is one, else the coding-agent session found above this process, kept to
/// one stable member name. `None` for a SessionEnd hook that cannot tell which session it ends: that does nothing,
/// quietly, because it must never fail a session's exit and never act as anyone else.
pub(crate) fn identify(who: &Who, call: Call, store: &SqliteStore) -> Result<Option<Caller>> {
    // The only thing the CLI knows about its caller is a typed name, which proves nothing.
    let declared = declared_name(who);
    let discover = discover_asked(who);
    // A worker holding a key bundle is who the bundle says, proven by its credential, and never anyone else.
    if let Some(path) = std::env::var_os("KLATCH_IDENTITY_FILE") {
        return identify_by_credential(
            std::path::Path::new(&path),
            declared.as_deref(),
            call,
            store,
        );
    }
    // A hook gets the session it was started for on standard input. It acts only as that session: a registry
    // record for another session (the parent that started this one) is never used (ticket #284).
    let is_hook = call.hook;
    let input = if is_hook {
        stdin_input()
    } else {
        HookInput::default()
    };
    let stdin_session = input.value.as_ref().and_then(session_id_of);
    // A Codex session has no registry record: the hook's session id (or the thread id of a command) names it (#341).
    let codex = codex_for(who, declared.is_some(), is_hook, &input);
    // What the walk up the process tree found, once: it gives the identity and, for a coding session, its directory.
    let found = walk_wanted(&declared, discover, &codex, nameless(&input)).then(discover_session);
    let session = found.as_ref().and_then(|r| r.as_ref().ok()).cloned();
    // A subagent that did not name itself is not guessed to be its parent (#503). The walk ran only when no name, key
    // bundle or Codex thread said who is calling, and a hook is the session's own plumbing, never refused.
    if let (false, Some(s)) = (is_hook, session.as_ref())
        && let Some(child) = discover_child(s)
    {
        return Err(refuse_child(s, child));
    }
    let session_dir = session_dir_of(session.as_ref(), codex.as_ref());
    let codex_session = codex.as_ref().map(|c| c.id.clone());
    // a name from how the session was launched is for discovered sessions only, never a spawned or opted-out one (#3453)
    let launch =
        discover && codex.is_none() && !super::seat::asked_dynamic() && !super::seat::opted_out();
    let launched_session = || match (is_hook, call.channel) {
        (true, _) => stdin_session.clone(),
        (false, true) => discover_session().ok().map(|f| f.session_id),
        (false, false) => std::env::var("CLAUDE_CODE_SESSION_ID").ok(),
    };
    // a typed name is a persistent seat, and interactive sessions that share it are numbered (#2771, #3453)
    let declared = match declared {
        Some(mut name) => {
            if launch
                && who.as_member.is_none()
                && let Some(sid) = launched_session()
                && let Some(base) =
                    super::launch::over_typed(store, &sid, &name, is_hook || call.channel)?
            {
                name = base;
            }
            let typed = super::numbered::Typed {
                name,
                derived: false,
                from_env: who.as_member.is_none(),
                stdin_session: stdin_session.as_deref(),
                stdin: input.value.as_ref(),
            };
            match super::numbered::settle(store, call, typed)? {
                Some(name) => Some(name),
                // a late end of a displaced session acts as nobody
                None => return Ok(None),
            }
        }
        // no typed name: the session's seat is claimed and noted here, and it stays session evidence below
        None => {
            let cwd = input.value.as_ref().and_then(|v| v.get("cwd")?.as_str());
            if launch
                && (is_hook || call.channel)
                && let Some(sid) = launched_session()
                && let Some(base) = super::launch::untyped(store, &sid, cwd, call.session_end)?
            {
                let typed = super::numbered::Typed {
                    name: base,
                    derived: true,
                    from_env: true,
                    stdin_session: Some(&sid),
                    stdin: input.value.as_ref(),
                };
                if super::numbered::settle(store, call, typed)?.is_none() {
                    return Ok(None);
                }
            }
            None
        }
    };
    let probe = Probe {
        declared,
        found,
        codex,
        is_hook,
        stdin_session: stdin_session.as_deref(),
    };
    let is_codex = probe.codex.is_some();
    let (evidence, notice) = probe.evidence(store);
    let claude_code = runs_claude_code(&evidence, is_codex);
    // A SessionEnd hook that cannot tell which session it ends does nothing, quietly.
    if call.session_end && matches!(evidence, PeerEvidence::None) {
        return Ok(None);
    }
    // With nothing else to go on, say that it was the input (`main` puts it where the model reads it).
    if let (Some(why), PeerEvidence::None) = (input.unreadable, &evidence) {
        return refuse_unreadable(why, call);
    }
    if let Some(n) = notice {
        eprintln!("klatch: {n}");
    }
    let evidence = settle_name(evidence, store)?;
    let principal = unshadowed_principal(resolve_principal(&LocalIdentity, &evidence)?, store)?;
    // a parent that ends releases the dynamic seats it left unreleased (#2771); the end of a session never fails
    if call.session_end {
        let _ = store.release_children_of(&principal.member, now());
    }
    Ok(Some(Caller {
        principal,
        session,
        session_dir,
        stdin_session,
        stdin: input.value,
        unreadable_input: input.unreadable,
        claude_code,
        codex_session,
    }))
}

/// A typed name that a credentialed member holds is renamed, and the caller is told (#2854): the new name has none of
/// that member's role, clearance or sealed-label keys. A name no credential holds comes back as it was.
fn unshadowed_principal(principal: Principal, store: &SqliteStore) -> Result<Principal> {
    let typed = principal.member.clone();
    let principal = crate::gateway::unshadow(store, principal)?;
    if principal.member != typed {
        eprintln!(
            "klatch: {}",
            crate::gateway::shadow_notice(&typed, &principal.member)
        );
    }
    Ok(principal)
}

/// A hook whose input could not be read and that nothing else names acts as nobody. At SessionEnd there is no one to
/// tell but the log, and a session's exit never fails.
fn refuse_unreadable(why: Unreadable, call: Call) -> Result<Option<Caller>> {
    if !call.session_end {
        return Err(why.into());
    }
    eprintln!("klatch: {why}");
    Ok(None)
}

/// The caller is the member of a key bundle, if its credential is live in the registry. A typed name is accepted only
/// if it is the bundle's own; a failure is recorded without the token, and nothing falls back to a weaker identity.
fn identify_by_credential(
    path: &std::path::Path,
    declared: Option<&str>,
    call: Call,
    store: &SqliteStore,
) -> Result<Option<Caller>> {
    let bundle = crate::keys::Bundle::read(path)?;
    if let Some(name) = declared.filter(|n| *n != bundle.member) {
        let _ = name;
        bail!(
            "this process holds a credential for {}, so it cannot act as another member",
            bundle.member
        );
    }
    let at = now();
    let checked = match crate::gateway::check_credential(store, at, &bundle.member, &bundle.token) {
        Ok(checked) => checked,
        Err(e) => {
            let _ = crate::store::PolicyStore::record_refusal(
                store,
                &crate::store::NewRefusal::new(&bundle.member, "", "credential", "credential"),
                at,
            );
            return Err(e.into());
        }
    };
    let input = if call.hook {
        stdin_input()
    } else {
        HookInput::default()
    };
    let stdin_session = input.value.as_ref().and_then(session_id_of);
    let evidence = PeerEvidence::Credential {
        member: bundle.member,
    };
    Ok(Some(Caller {
        // the process keeps the token it proved: a long-running command ends with it, not with the member (#2344)
        principal: resolve_principal(&LocalIdentity, &evidence)?.with_proof_of(&checked),
        session: None,
        session_dir: None,
        stdin_session,
        stdin: input.value,
        unreadable_input: input.unreadable,
        claude_code: false,
        codex_session: None,
    }))
}

/// The caller of `klatch serve --stdio --ssh-key <label>` (#107): the member the human mapped the label to, and nobody
/// else. The label comes from the command line sshd runs, which the administrator wrote in `authorized_keys`; nothing
/// the remote sends is looked at (no typed name, no environment variable, no `SSH_ORIGINAL_COMMAND`), so `who` must
/// carry no name of its own. An unmapped label is refused with the rule and the next step, and the refusal is kept.
pub(crate) fn identify_by_ssh_key(who: &Who, label: &str, store: &SqliteStore) -> Result<Caller> {
    if names_itself(who) {
        bail!(
            "the member of this session is fixed by the ssh key {label}; --as-member, --discover and --codex are refused with --ssh-key"
        );
    }
    if !crate::gateway::valid_ssh_key_label(label) {
        bail!(
            "the ssh key label {label:?} is not a bare word of 1 to 40 letters, digits, '.', '_' or '-'; use the label the human gave `klatch admin ssh-key`"
        );
    }
    let evidence = PeerEvidence::SshForcedKey {
        label: label.to_string(),
    };
    let principal = crate::gateway::SshKeyIdentity::new(store).resolve(&evidence)?;
    if principal.attribution != crate::domain::Attribution::Verified {
        let _ = crate::store::PolicyStore::record_refusal(
            store,
            &crate::store::NewRefusal::new(
                &format!("ssh-key:{label}"),
                "",
                "serve",
                "ssh-key-unmapped",
            ),
            now(),
        );
        bail!(
            "refused (rule ssh-key-unmapped): the ssh key {label} is not mapped to a member; the human maps it at a terminal with `klatch admin ssh-key {label} <member>`"
        );
    }
    Ok(Caller {
        principal,
        session: None,
        session_dir: None,
        stdin_session: None,
        stdin: None,
        unreadable_input: None,
        claude_code: false,
        codex_session: None,
    })
}

/// What `identify` found out about the caller before deciding.
struct Probe<'a> {
    declared: Option<String>,
    found: Option<Result<Found, Miss>>,
    codex: Option<CodexSession>,
    is_hook: bool,
    stdin_session: Option<&'a str>,
}

impl Probe<'_> {
    /// The evidence and, when there is none, a notice saying how to give a name.
    fn evidence(self, store: &SqliteStore) -> (PeerEvidence, Option<String>) {
        if let Some(codex) = self.codex {
            return (codex.evidence, None);
        }
        match (self.declared, self.found, self.is_hook) {
            (None, Some(f), true) => hook_evidence(self.stdin_session, f, &|sid| {
                store.member_of_session(sid).ok().flatten()
            }),
            (None, Some(f), false) => gather_evidence(None, Some(&|| f.clone())),
            (declared, _, _) => gather_evidence(declared, None),
        }
    }
}

/// A session keeps one member name for its life and never shares it with another session (ticket #170).
fn settle_name(evidence: PeerEvidence, store: &SqliteStore) -> Result<PeerEvidence> {
    match evidence {
        PeerEvidence::Session { session_id, name } => {
            let member = ensure_session_member(store, &session_id, name.as_deref(), now())?;
            Ok(PeerEvidence::Session {
                name: Some(member),
                session_id,
            })
        }
        other => Ok(other),
    }
}

#[cfg(test)]
mod helper_tests;
#[cfg(test)]
mod race_tests;
#[cfg(test)]
mod survivor_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Attribution;
    use crate::gateway::FixedIdentity;
    use crate::harness::Liveness;

    fn declared(name: Option<&str>) -> PeerEvidence {
        name.map_or(PeerEvidence::None, |n| PeerEvidence::DeclaredName(n.into()))
    }

    #[test]
    fn only_an_unreadable_input_that_names_no_session_stops_the_walk() {
        let input = |value, unreadable| HookInput { value, unreadable };
        let id = || Some(serde_json::json!({"session_id": "s-1"}));
        let late = Some(Unreadable::Late);
        assert!(nameless(&input(None, late)));
        assert!(!nameless(&input(id(), late)));
        assert!(!nameless(&input(None, None)));
        assert!(walk_wanted(&None, true, &None, false));
        assert!(!walk_wanted(&None, true, &None, true));
        assert!(!walk_wanted(&Some("a".into()), true, &None, false));
        assert!(!walk_wanted(&None, false, &None, false));
    }

    fn found(name: Option<&str>) -> Found {
        Found {
            session_id: "sess-0123456789".into(),
            name: name.map(Into::into),
            cwd: "/w".into(),
            pid: 10,
        }
    }

    #[test]
    fn a_name_the_user_gave_wins_and_discovery_is_not_run() {
        let boom = || -> Result<Found, Miss> { panic!("the registry must not be consulted") };
        let (ev, notice) = gather_evidence(Some("alice".into()), Some(&boom));
        assert_eq!(ev, PeerEvidence::DeclaredName("alice".into()));
        assert_eq!(notice, None);
    }

    #[test]
    fn without_a_name_or_discovery_there_is_no_evidence_and_no_registry_read() {
        assert_eq!(gather_evidence(None, None), (PeerEvidence::None, None));
    }

    #[test]
    fn a_discovered_session_becomes_session_evidence() {
        let ok = || Ok(found(Some("klatch-1b")));
        let (ev, notice) = gather_evidence(None, Some(&ok));
        assert_eq!(
            ev,
            PeerEvidence::Session {
                session_id: "sess-0123456789".into(),
                name: Some("klatch-1b".into())
            }
        );
        assert_eq!(notice, None);
    }

    #[test]
    fn a_miss_says_so_and_falls_back_to_no_evidence() {
        let none = || Err(Miss::NoSession);
        let (ev, notice) = gather_evidence(None, Some(&none));
        assert_eq!(ev, PeerEvidence::None);
        assert!(notice.unwrap().contains("no running session"));
        let stale = || Err(Miss::Stale(Liveness::Reused));
        let (ev, notice) = gather_evidence(None, Some(&stale));
        assert_eq!(ev, PeerEvidence::None);
        assert!(notice.unwrap().contains("stale"));
    }

    #[test]
    fn only_a_session_found_by_the_walk_is_taken_for_claude_code() {
        let session = PeerEvidence::Session {
            session_id: "s".into(),
            name: None,
        };
        assert!(runs_claude_code(&session, false));
        // Codex names its session too, but it is not a verified process and has no registry record: the floor (#884).
        assert!(!runs_claude_code(&session, true));
        for other in [
            PeerEvidence::None,
            PeerEvidence::DeclaredName("claude-code".into()),
            PeerEvidence::Credential {
                member: "worker".into(),
            },
            PeerEvidence::bearer("t"),
        ] {
            assert!(!runs_claude_code(&other, false), "{other:?}");
        }
    }

    #[test]
    fn a_discovered_session_is_a_never_verified_caller() {
        let ok = || Ok(found(None));
        let (ev, _) = gather_evidence(None, Some(&ok));
        let p = LocalIdentity.resolve(&ev).unwrap();
        assert_eq!(p.attribution, Attribution::Unattributed);
        assert_eq!(p.member, "session-sess-012");
    }

    #[test]
    fn the_cli_depends_on_the_identity_trait_so_a_fake_identity_decides_the_caller() {
        let fake = FixedIdentity(Principal::verified("carol"));
        let p = resolve_principal(&fake, &declared(Some("whatever"))).unwrap();
        assert_eq!(
            (p.member.as_str(), p.attribution),
            ("carol", Attribution::Verified)
        );
        let p = resolve_principal(&fake, &declared(None)).unwrap();
        assert_eq!(p.member, "carol");
    }

    #[test]
    fn with_the_declared_name_identity_a_typed_name_is_unattributed() {
        let p = resolve_principal(&LocalIdentity, &declared(Some("alice"))).unwrap();
        assert_eq!(
            (p.member.as_str(), p.attribution),
            ("alice", Attribution::Unattributed)
        );
    }

    #[test]
    fn a_missing_or_invalid_name_is_an_error_naming_the_variable() {
        for declared in [None, Some(String::new()), Some("bad name".into())] {
            let evidence = gather_evidence(declared, None).0;
            let err = resolve_principal(&LocalIdentity, &evidence)
                .unwrap_err()
                .to_string();
            assert!(err.contains("KLATCH_NAME"), "{err}");
        }
    }
}

#[cfg(test)]
mod hook_identity_tests {
    use super::*;

    fn found(sid: &str, name: &str) -> Result<Found, Miss> {
        Ok(Found {
            session_id: sid.into(),
            name: Some(name.into()),
            cwd: "/x".into(),
            pid: 1,
        })
    }

    fn none(_: &str) -> Option<String> {
        None
    }

    fn mapped(sid: &str) -> Option<String> {
        (sid == "child").then(|| "proj-child".to_string())
    }

    #[test]
    fn a_record_for_the_session_the_hook_was_started_for_is_used() {
        let (e, notice) = hook_evidence(Some("child"), found("child", "proj-child"), &none);
        assert!(matches!(e, PeerEvidence::Session { ref session_id, .. } if session_id == "child"));
        assert!(notice.is_none());
    }

    #[test]
    fn a_record_for_another_session_is_never_used_and_the_remembered_member_is() {
        let (e, _) = hook_evidence(Some("child"), found("parent", "klatch-1b"), &mapped);
        assert!(
            matches!(e, PeerEvidence::DeclaredName(ref n) if n == "proj-child"),
            "{e:?}"
        );
    }

    #[test]
    fn a_record_for_another_session_with_nothing_remembered_gives_no_identity() {
        let (e, notice) = hook_evidence(Some("stranger"), found("parent", "klatch-1b"), &mapped);
        assert!(
            matches!(e, PeerEvidence::None),
            "acted as the parent: {e:?}"
        );
        assert!(
            notice.is_some_and(|n| n.contains("not the session")),
            "no explanation"
        );
    }

    #[test]
    fn no_record_at_all_falls_back_to_the_remembered_member() {
        let (e, _) = hook_evidence(Some("child"), Err(Miss::NoSession), &mapped);
        assert!(
            matches!(e, PeerEvidence::DeclaredName(ref n) if n == "proj-child"),
            "{e:?}"
        );
        let (e, _) = hook_evidence(Some("child"), Err(Miss::NoSession), &none);
        assert!(matches!(e, PeerEvidence::None));
    }

    #[test]
    fn without_a_session_id_on_standard_input_the_walk_decides_as_before() {
        let (e, _) = hook_evidence(None, found("parent", "klatch-1b"), &mapped);
        assert!(
            matches!(e, PeerEvidence::Session { ref session_id, .. } if session_id == "parent")
        );
    }
}

#[cfg(test)]
mod member_name_tests {
    use super::*;

    fn store() -> crate::store::test_dir::In<SqliteStore> {
        crate::store::test_dir::In::new("names", |dir| {
            SqliteStore::open(&dir.join("t.db"), &crate::store::insecure_test_key()).unwrap()
        })
    }

    #[test]
    fn a_new_session_with_a_free_name_keeps_the_name_and_is_remembered() {
        let s = store();
        assert_eq!(
            ensure_session_member(&*s, "sid-aaaa1111", Some("proj-20"), 1).unwrap(),
            "proj-20"
        );
        assert_eq!(
            s.member_of_session("sid-aaaa1111").unwrap().as_deref(),
            Some("proj-20")
        );
    }

    #[test]
    fn a_renamed_session_keeps_its_first_name() {
        let s = store();
        ensure_session_member(&*s, "sid-aaaa1111", Some("proj-20"), 1).unwrap();
        assert_eq!(
            ensure_session_member(&*s, "sid-aaaa1111", Some("renamed-by-user"), 2).unwrap(),
            "proj-20"
        );
    }

    #[test]
    fn a_second_session_with_the_same_name_gets_a_suffix_from_its_session_id_and_keeps_it() {
        let s = store();
        ensure_session_member(&*s, "sid-aaaa1111", Some("proj-20"), 1).unwrap();
        let second = ensure_session_member(&*s, "sid-bbbb2222", Some("proj-20"), 2).unwrap();
        assert_ne!(second, "proj-20");
        assert!(
            second.starts_with("proj-20-") && second.len() <= 40,
            "{second}"
        );
        assert_eq!(
            ensure_session_member(&*s, "sid-bbbb2222", Some("proj-20"), 3).unwrap(),
            second
        );
        assert_eq!(
            ensure_session_member(&*s, "sid-aaaa1111", Some("proj-20"), 4).unwrap(),
            "proj-20",
            "the first is untouched"
        );
    }

    #[test]
    fn a_long_name_still_fits_with_a_suffix_and_a_session_with_no_name_is_named_from_its_id() {
        let s = store();
        let long = "n".repeat(40);
        ensure_session_member(&*s, "sid-aaaa1111", Some(&long), 1).unwrap();
        let second = ensure_session_member(&*s, "sid-bbbb2222", Some(&long), 2).unwrap();
        assert!(second.len() <= 40 && second != long, "{second}");
        assert_eq!(
            ensure_session_member(&*s, "0123456789abcdef", None, 3).unwrap(),
            "session-01234567"
        );
    }
}

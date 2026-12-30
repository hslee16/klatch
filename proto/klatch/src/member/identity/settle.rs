//! Settling the seat of a call: the typed or launch name it goes by (#2771, #3453).

use super::*;

/// What settling the seat of a call reads.
pub(super) struct Asked<'a> {
    pub(super) who: &'a Who,
    pub(super) call: Call,
    pub(super) stdin_session: Option<&'a str>,
    pub(super) input: &'a HookInput,
    /// Whether the name may come from how the session was launched.
    pub(super) launch: bool,
}

impl Asked<'_> {
    /// The session whose launch name is asked for.
    fn launched_session(&self) -> Option<String> {
        match (self.call.hook, self.call.channel) {
            (true, _) => self.stdin_session.map(str::to_string),
            (false, true) => discover_session().ok().map(|f| f.session_id),
            (false, false) => std::env::var("CLAUDE_CODE_SESSION_ID").ok(),
        }
    }

    /// Whether the launch name of a typed name may replace it: never one given with `--as-member`.
    fn may_replace_typed(&self) -> bool {
        self.launch && self.who.as_member.is_none()
    }

    /// Whether an untyped session may be named from its launch: only where klatch itself runs for the session.
    fn may_name_untyped(&self) -> bool {
        self.launch && (self.call.hook || self.call.channel)
    }

    /// The launch name that replaces the typed `name`, when there is one.
    fn launch_name_over(&self, store: &SqliteStore, name: &str) -> Result<Option<String>> {
        if !self.may_replace_typed() {
            return Ok(None);
        }
        let Some(sid) = self.launched_session() else {
            return Ok(None);
        };
        let klatch_runs = self.call.hook || self.call.channel;
        super::super::launch::over_typed(store, &sid, name, klatch_runs)
    }

    /// The session and the launch name of an untyped call, when there is one.
    fn launch_name(
        &self,
        store: &SqliteStore,
        cwd: Option<&str>,
    ) -> Result<Option<(String, String)>> {
        if !self.may_name_untyped() {
            return Ok(None);
        }
        let Some(sid) = self.launched_session() else {
            return Ok(None);
        };
        let base = super::super::launch::untyped(store, &sid, cwd, self.call.session_end)?;
        Ok(base.map(|base| (sid, base)))
    }
}

/// How the seat of a call was settled: go on with this typed name (`None` leaves it to the session evidence), or act
/// as nobody.
pub(super) enum Settled {
    Name(Option<String>),
    Nobody,
}

/// A typed name is a persistent seat, and interactive sessions that share it are numbered (#2771, #3453). With no
/// typed name the session's seat is claimed and noted here, and it stays session evidence.
pub(super) fn settle_declared(
    asked: &Asked,
    store: &SqliteStore,
    declared: Option<String>,
) -> Result<Settled> {
    match declared {
        Some(name) => settle_typed(asked, store, name),
        None => settle_untyped(asked, store),
    }
}

fn settle_typed(asked: &Asked, store: &SqliteStore, mut name: String) -> Result<Settled> {
    let Asked { who, call, .. } = *asked;
    if let Some(base) = asked.launch_name_over(store, &name)? {
        name = base;
    }
    let typed = super::super::numbered::Typed {
        name,
        derived: false,
        from_env: who.as_member.is_none(),
        stdin_session: asked.stdin_session,
        stdin: asked.input.value.as_ref(),
    };
    Ok(match super::super::numbered::settle(store, call, typed)? {
        Some(name) => Settled::Name(Some(name)),
        None => Settled::Nobody,
    })
}

fn settle_untyped(asked: &Asked, store: &SqliteStore) -> Result<Settled> {
    let call = asked.call;
    let value = asked.input.value.as_ref();
    let cwd = value.and_then(|v| v.get("cwd")?.as_str());
    if let Some((sid, base)) = asked.launch_name(store, cwd)? {
        let typed = super::super::numbered::Typed {
            name: base,
            derived: true,
            from_env: true,
            stdin_session: Some(&sid),
            stdin: value,
        };
        if super::super::numbered::settle(store, call, typed)?.is_none() {
            return Ok(Settled::Nobody);
        }
    }
    Ok(Settled::Name(None))
}

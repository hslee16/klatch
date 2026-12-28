//! `klatch session tool|stop|compact` (#3096): the lifecycle events that carry facts, taking them from flags instead of a
//! harness's hook JSON. The same bookkeeping as the `PostToolUse` and `Stop` hooks, under the same consents (a flag per
//! consent, as on `klatch hook`); nothing records an argument or an output, only a class, a repo-relative path and a count.

use super::*;
use crate::args::SessionCmd;
use klatch::domain::{StartSource, ToolClass, is_plain_repo_path};

pub(super) fn run(ctx: &Ctx, cmd: SessionCmd) -> Result<()> {
    let t = ctx.t;
    match cmd {
        SessionCmd::Tool {
            class,
            path,
            checkpoint,
            machine_status,
            passive_claims,
        } => {
            let class = ToolClass::from_word(&class).ok_or_else(|| {
                anyhow::anyhow!("a tool class is one of edit, write, run, read or other")
            })?;
            if path.as_deref().is_some_and(|p| !is_plain_repo_path(p)) {
                anyhow::bail!("--path is a repo-relative path: not absolute, no `..` part");
            }
            // only an edit or a write names a file worth recording or claiming
            let path = path.filter(|_| class.keeps_paths());
            let _ = t.sign_of_life();
            // counted as the tool hook is, so `stats --me` has the call and the time around it (#3096)
            let _ = t.record_hook_run("PostToolUse", 0);
            if checkpoint {
                let _ = t.note_tool(class.word(), path.as_deref());
            }
            super::machine_status::on_tool_use(t, machine_status);
            if let Some(line) = path
                .as_deref()
                .filter(|_| passive_claims)
                .and_then(|p| super::passive::claim_path(t, p))
            {
                println!("{line}");
            }
        }
        SessionCmd::Stop {
            waiting,
            checkpoint,
            machine_status,
            passive_claims,
        } => {
            let _ = t.record_stop(usize::from(waiting), 0);
            let _ = t.record_hook_run("Stop", 0);
            super::machine_status::on_stop(t, machine_status, waiting);
            super::checkpoint::stop_checkpoint(t, checkpoint);
            super::passive::release(t, passive_claims);
        }
        SessionCmd::Compact { checkpoint } => {
            super::checkpoint::stop_checkpoint(t, checkpoint);
            let _ = t.record_hook_run(klatch::domain::COMPACTION, 0);
            let (text, _) = session_start(&SessionStart {
                t,
                me: ctx.me,
                now: ctx.now,
                source: Some(StartSource::Compact),
                board: None,
                no_join: true,
                bin: &klatch::domain::model_bin_here,
                join: &|room| t.join(room),
            })?;
            print!("{text}");
        }
        SessionCmd::Bind {
            session_id,
            harness_pid,
        } => bind(t, ctx.me, (&session_id, harness_pid))?,
        SessionCmd::Start { .. } | SessionCmd::Prompt { .. } | SessionCmd::End { .. } => {
            unreachable!("rewritten to a hook before dispatch")
        }
    }
    Ok(())
}

/// `klatch session bind` (#3185): record the harness process above this command and note the session id for the caller.
/// The pid is checked first (a process above this command, nothing else), then the id is noted (refused when another
/// member holds it), then the record is written; a refusal writes nothing.
fn bind(t: &dyn Transport, me: &str, (session_id, harness_pid): (&str, u32)) -> Result<()> {
    use klatch::harness::{NotRecordedPiOmp, PsTable, SessionFactsPiOmp};
    let from = std::process::id();
    let dir = klatch::member::piomp_dir().ok_or_else(|| {
        anyhow::anyhow!("klatch's home is not known (no HOME), so nothing can be recorded")
    })?;
    let domain = klatch::harness::this_pid_domain();
    let refused = |why: NotRecordedPiOmp| match why {
        NotRecordedPiOmp::NotAncestor => anyhow::anyhow!(
            "--harness-pid {harness_pid} is not a process above this command: only the harness that runs klatch can be recorded"
        ),
        NotRecordedPiOmp::TableUnreadable => {
            anyhow::anyhow!("the process table could not be read; nothing was recorded")
        }
        NotRecordedPiOmp::Unwritable => {
            anyhow::anyhow!("the record could not be written safely; nothing was recorded")
        }
    };
    klatch::harness::piomp_is_above(from, harness_pid, &PsTable).map_err(refused)?;
    t.bind_session(session_id)?;
    let cwd = std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let facts = SessionFactsPiOmp {
        session_id,
        cwd: &cwd,
        name: Some(me),
    };
    klatch::harness::write_piomp_record(&dir, (from, harness_pid), &facts, (&PsTable, domain))
        .map_err(refused)?;
    Ok(())
}

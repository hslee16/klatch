//! `klatch init`: writes the Claude Code hook entries that call this binary, with consent per scope.
//! The pure parts (building the hook command, merging into a settings file, showing a diff) live here so they are
//! testable; the prompting and file writing are in `run`.

use anyhow::{Context, bail};
use klatch::domain::shown_path;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// Where `init` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Scope {
    Project,
    User,
    Both,
}

/// What the user asked for on the command line.
pub struct Options {
    pub scope: Option<Scope>,
    pub board: Option<String>,
    pub yes: bool,
    /// Do not join new sessions to the default lobby at session start.
    pub no_lobby: bool,
    /// Do not install the SessionEnd hook that marks a finished session done.
    pub no_session_end: bool,
    /// The PreToolUse claim hook (#33) and the wake hook (#37): opt in, opt out, or leave as is.
    pub enforce: Switch,
    pub wake: Switch,
    /// The inbox wake (#3168): a plain async SessionStart hook that wakes an idle session through its own inbox socket.
    pub wake_inbox: Switch,
    /// The machine checkpoint (#1408): the Stop hook, and a flag on the PostToolUse and SessionEnd hooks that records
    /// tool classes and edited paths and writes the checkpoint. Opt in, opt out, or leave as is.
    pub checkpoint: Switch,
    /// Passive claims (#1401): a flag on the PostToolUse, SessionEnd and Stop hooks that claims the path of each file a
    /// member edits and releases it at the end of the turn. Opt in, opt out, or leave as is.
    pub passive_claims: Switch,
    /// The machine status (#1403): the same flag on the PostToolUse and SessionEnd hooks and the shared Stop hook, which
    /// set `working (auto)`, `idle (auto)` or `parked (auto)` from activity. On by default for a fresh install (#2766), else opt in, opt out, or leave as is.
    pub machine_status: Switch,
    /// The stop warning (#1344): a flag on the PostToolUse and SessionEnd hooks and the shared Stop hook, which prints one
    /// warn-only line when a turn ends with background tasks or crons still running. Opt in, opt out, or leave as is.
    pub stop_warn: Switch,
    /// The stop mail (#3059, #3157): a flag on the PostToolUse and SessionEnd hooks and the shared Stop hook, which blocks a
    /// headless worker's stop while mail addressed to it is unread. Opt in, opt out, or leave as is.
    pub stop_mail: Switch,
    /// The pre-edit warning (#1402): an own PreToolUse entry that tells a member when another holds the path it is about
    /// to edit. Opt in, opt out, or leave as is.
    pub pre_edit_warn: Switch,
    /// The first-edit passive claim (#1458): the same entry also claims the path before the edit (needs passive claims).
    pub pre_edit_claims: Switch,
    /// The ensure-receivers hook (#1341): SessionStart and Stop entries that run a configured command for local
    /// receivers (never the forwarder). Opt in with a command, opt out, or leave as is.
    pub ensure_receivers: Ensure,
    /// The reply instruction in the project's CLAUDE.md (#3478): offered when left as is and there is someone to ask.
    pub reply_note: Switch,
    /// Remove every hook klatch wrote instead of installing (#436); nothing else in the settings is touched.
    pub uninstall: bool,
    /// With `harness`: install on a harness version the extension was not tested on (#3081).
    pub force: bool,
    /// Install into Codex's hooks.json instead of Claude Code's settings (#782).
    pub codex: bool,
    /// Install the Pi or omp extension instead of Claude Code's hooks (#3081), in the user scope or at `extension_dir`.
    pub harness: Option<crate::init_pi_omp::Harness>,
    /// The directory the extension is put in, to be loaded with `-e` (never a project).
    pub extension_dir: Option<PathBuf>,
    /// Register the klatch channel MCP server with Claude Code (#2784): `--channel[=SCOPE]`.
    pub channel: Option<channel::Request>,
}

/// Where `init` reads answers from and writes its questions and results to.
pub struct Io<'a> {
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
    /// Both ends are a terminal that can draw: questions are menus, and the diff is coloured unless `NO_COLOR` is set
    /// (#3482). Piped answers, tests and scripts read and write plain lines.
    pub fancy: bool,
}

/// The places `init` works with: the project it was run in, the home directory (if known) and this binary.
pub struct Places<'a> {
    pub project_dir: &'a Path,
    pub home: Option<&'a Path>,
    pub bin: &'a Path,
    /// Where Codex keeps its files (`CODEX_HOME`, else `.codex` under the home), for `init --codex`.
    pub codex_home: Option<&'a Path>,
}

/// What the user decided, by flag or by answering.
struct Choices {
    scope: Scope,
    board: Option<String>,
    join: bool,
    session_end: bool,
    enforce: Switch,
    wake: Switch,
    wake_inbox: Switch,
    checkpoint: Switch,
    passive_claims: Switch,
    machine_status: Switch,
    stop_warn: Switch,
    stop_mail: Switch,
    pre_edit_warn: Switch,
    pre_edit_claims: Switch,
    ensure: Ensure,
    /// The seat name the project settings carry as `env.KLATCH_NAME` (#2784), when `--channel` is on.
    channel_name: Option<String>,
}

/// A settings file and what it would become.
pub(crate) struct Plan {
    pub(crate) label: &'static str,
    pub(crate) path: PathBuf,
    pub(crate) existing: Option<Value>,
    pub(crate) merged: Value,
}

impl Io<'_> {
    fn read_line(&mut self) -> anyhow::Result<String> {
        let mut line = String::new();
        self.input.read_line(&mut line)?;
        Ok(line.trim().to_ascii_lowercase())
    }

    /// Ask a yes or no question; an empty answer, end of input and anything but yes mean `default`.
    pub(crate) fn ask(&mut self, question: &str, default_yes: bool) -> anyhow::Result<bool> {
        if self.fancy {
            return prompt::confirm(question, default_yes);
        }
        write!(
            self.out,
            "{question} [{}] ",
            if default_yes { "Y/n" } else { "y/N" }
        )?;
        self.out.flush()?;
        Ok(match self.read_line()?.as_str() {
            "" => default_yes,
            "y" | "yes" => true,
            _ => false,
        })
    }

    /// A setting that is on unless switched off by a flag, and is not asked about under `--yes`.
    pub(crate) fn on_unless(
        &mut self,
        off: bool,
        yes: bool,
        question: &str,
    ) -> anyhow::Result<bool> {
        if off {
            return Ok(false);
        }
        if yes {
            return Ok(true);
        }
        self.ask(question, true)
    }

    /// The one line that says what the next question means, set apart from the one before it.
    fn explain(&mut self, line: &str) -> anyhow::Result<()> {
        Ok(writeln!(self.out, "\n{line}")?)
    }

    fn choose_scope(&mut self, options: &Options) -> anyhow::Result<Scope> {
        if let Some(scope) = options.scope {
            return Ok(scope);
        }
        if options.yes {
            bail!("init --yes asks nothing, so it needs --scope project, user or both");
        }
        let word = self.pick(&SCOPE_QUESTION)?;
        match word.as_str() {
            "" | "project" => Ok(Scope::Project),
            "user" => Ok(Scope::User),
            "both" => Ok(Scope::Both),
            other => bail!(
                "unknown scope \"{}\": say project, user or both",
                klatch::domain::shown(other)
            ),
        }
    }

    /// A question with a fixed set of answers, the first of which is the default: a menu on a terminal, else its
    /// lines and one line of input (empty for the default).
    pub(crate) fn pick(&mut self, q: &prompt::Choice) -> anyhow::Result<String> {
        if self.fancy {
            return prompt::select(self.out, q);
        }
        writeln!(self.out, "{}", q.title)?;
        for (word, means) in q.options {
            writeln!(self.out, "  {word}: {means}")?;
        }
        let words: Vec<&str> = q.options.iter().map(|(w, _)| *w).collect();
        let last = words.len() - 1;
        write!(
            self.out,
            "{} or {} [{}]: ",
            words[..last].join(", "),
            words[last],
            words[0]
        )?;
        self.out.flush()?;
        self.read_line()
    }

    pub(crate) fn choose_board(&mut self, options: &Options) -> anyhow::Result<Option<String>> {
        if let Some(room) = &options.board {
            return Ok(Some(room.clone()));
        }
        if options.yes {
            return Ok(None);
        }
        self.explain("The board shows who is doing what. Showing it reads the lobby before the session joins.")?;
        let show = self.ask("Show the board when a session starts?", false)?;
        Ok(show.then(|| "lobby".to_string()))
    }

    fn choose(&mut self, options: &Options) -> anyhow::Result<Choices> {
        let scope = self.choose_scope(options)?;
        let board = self.choose_board(options)?;
        // Joining the default lobby at session start is on: installing the hooks is the consent (DESIGN section 24,
        // 25.10).
        if !options.no_lobby && !options.yes {
            self.explain("The lobby is the room every session shares. Without it, others cannot message you.")?;
        }
        let join = self.on_unless(
            options.no_lobby,
            options.yes,
            "Add each new session to the lobby?",
        )?;
        // The SessionEnd hook is on by default: it only marks the session done in klatch's own store.
        if !options.no_session_end && !options.yes {
            self.explain("Without this, an ended session stays on the board for a while.")?;
        }
        let session_end = self.on_unless(
            options.no_session_end,
            options.yes,
            "Mark a session done when it ends?",
        )?;
        if options.checkpoint == Switch::On && !session_end {
            bail!("--checkpoint needs the SessionEnd hook, which --no-session-end leaves out");
        }
        if options.machine_status == Switch::On && !session_end {
            bail!(
                "--machine-status needs the SessionEnd hook (it marks the session done), which --no-session-end leaves out"
            );
        }
        Ok(Choices {
            scope,
            board,
            join,
            session_end,
            enforce: options.enforce,
            wake: options.wake,
            wake_inbox: options.wake_inbox,
            checkpoint: options.checkpoint,
            passive_claims: options.passive_claims,
            machine_status: options.machine_status,
            stop_warn: options.stop_warn,
            stop_mail: options.stop_mail,
            pre_edit_warn: options.pre_edit_warn,
            pre_edit_claims: options.pre_edit_claims,
            ensure: options.ensure_receivers.clone(),
            channel_name: None,
        })
    }
}

/// The settings files a scope writes to, with a label for each.
pub(crate) fn targets(
    scope: Scope,
    places: &Places,
) -> anyhow::Result<Vec<(&'static str, PathBuf)>> {
    let mut targets = Vec::new();
    if matches!(scope, Scope::Project | Scope::Both) {
        targets.push((
            "project",
            places
                .project_dir
                .join(".claude")
                .join("settings.local.json"),
        ));
    }
    if matches!(scope, Scope::User | Scope::Both) {
        let home = places
            .home
            .context("HOME is not set, so the user settings file cannot be found")?;
        targets.push(("user", home.join(".claude").join("settings.json")));
    }
    Ok(targets)
}

/// The current content of a settings file, if there is one.
pub(crate) fn read_settings(path: &Path) -> anyhow::Result<Option<Value>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = klatch::harness::hooks_pointer::read_settings_text(path)
        .with_context(|| format!("reading {}", shown_path(path)))?;
    let value = serde_json::from_str(&text).with_context(|| {
        format!(
            "{} is not valid JSON; nothing was written",
            shown_path(path)
        )
    })?;
    Ok(Some(value))
}

/// Read and merge one settings file; any failure stops the whole run before anything is written.
fn plan(label: &'static str, path: PathBuf, bin: &str, choices: &Choices) -> anyhow::Result<Plan> {
    let existing = read_settings(&path)?;
    let refuse = |e: String| anyhow::anyhow!("{}: {e}; nothing was written", shown_path(&path));
    // Machine status is on by default (#2766), but only for a fresh install: a file that already holds klatch's
    // PostToolUse hook keeps the choice it has (init records a removal only as the flag's absence, so a re-run must
    // not turn it back on). It needs the SessionEnd hook, so `--no-session-end` leaves it out.
    let fresh = !existing.as_ref().is_some_and(has_our_post_tool_use);
    let machine_status = match choices.machine_status {
        Switch::Keep if fresh && choices.session_end => Switch::On,
        other => other,
    };
    let mut merged = merge_hooks(
        existing.as_ref(),
        bin,
        choices.board.as_deref(),
        choices.join,
    )
    .map_err(refuse)?;
    set_session_end(&mut merged, bin, choices.session_end).map_err(refuse)?;
    set_enforce(&mut merged, bin, choices.enforce).map_err(refuse)?;
    tend_wake(&mut merged, bin, choices.wake == Switch::Off).map_err(refuse)?;
    set_wake_inbox(&mut merged, bin, choices.wake_inbox).map_err(refuse)?;
    set_checkpoint(&mut merged, bin, choices.checkpoint).map_err(refuse)?;
    set_passive_claims(&mut merged, bin, choices.passive_claims).map_err(refuse)?;
    set_machine_status(&mut merged, bin, machine_status).map_err(refuse)?;
    set_stop_warn(&mut merged, bin, choices.stop_warn).map_err(refuse)?;
    set_stop_mail(&mut merged, bin, choices.stop_mail).map_err(refuse)?;
    drop_orphan_pre_edit_claims(&mut merged, bin).map_err(refuse)?;
    set_pre_edit_warn(&mut merged, bin, choices.pre_edit_warn).map_err(refuse)?;
    set_pre_edit_claims(&mut merged, bin, choices.pre_edit_claims).map_err(refuse)?;
    set_ensure_receivers(&mut merged, bin, &choices.ensure).map_err(refuse)?;
    if let Some(name) = choices
        .channel_name
        .as_deref()
        .filter(|_| label == "project")
    {
        channel::set_env_name(&mut merged, name).map_err(refuse)?;
    }
    Ok(Plan {
        label,
        path,
        existing,
        merged,
    })
}

/// Show the diff for one plan and write it, unless it is already in place or the user says no.
pub(crate) fn apply(plan: Plan, yes: bool, io: &mut Io) -> anyhow::Result<()> {
    let Plan {
        label,
        path,
        existing,
        merged,
    } = plan;
    if existing.as_ref() == Some(&merged) {
        writeln!(
            io.out,
            "{} ({label}): already up to date",
            shown_path(&path)
        )?;
        return Ok(());
    }
    let old = existing
        .as_ref()
        .map(serde_json::to_string_pretty)
        .transpose()?
        .unwrap_or_default();
    let new = serde_json::to_string_pretty(&merged)?;
    writeln!(io.out, "{} ({label}):", shown_path(&path))?;
    let colour = io.fancy && prompt::colour();
    write!(io.out, "{}", paint_diff(&settings_diff(&old, &new), colour))?;
    if !yes && !io.ask(&format!("Write {}?", shown_path(&path)), false)? {
        writeln!(io.out, "skipped {}", shown_path(&path))?;
        return Ok(());
    }
    write_settings(&path, &existing, &new, io)
}

/// Refuse when the file is no longer what the plan was built from (#2387): another program (a live session recording
/// a permission rule, an editor) changed it while a prompt was open, and writing the plan would drop that change.
/// The file is left as it is; the human runs the command again.
pub(crate) fn ensure_unchanged(path: &Path, read_then: &Option<Value>) -> Result<(), Changed> {
    if read_settings(path).ok().as_ref() == Some(read_then) {
        return Ok(());
    }
    Err(Changed(path.to_path_buf()))
}

/// Why a write was refused after the question (#2387): the file is not what the plan read, or can no longer be read.
#[derive(Debug)]
pub(crate) struct Changed(PathBuf);

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} changed while the question was open; nothing was written. Run the command again.",
            shown_path(&self.0)
        )
    }
}

impl std::error::Error for Changed {}

/// Write a file whole or not at all, keeping its mode of an existing one (#1722); see `atomic`.
pub(crate) fn write_whole(path: &Path, text: &str) -> anyhow::Result<()> {
    Ok(atomic::write_keeping_mode(path, text)?)
}

/// The first option set that only means something for Claude Code's settings, by its flag; `--scope` is not counted when
/// `piomp` (that installer has a scope of its own, and `--enforce` chooses the extension's claim enforcement, #3194).
pub(crate) fn claude_only_flag(options: &Options, piomp: bool) -> Option<&'static str> {
    let set = [
        (options.scope.is_some() && !piomp, "--scope"),
        (options.no_session_end, "--no-session-end"),
        (options.enforce != Switch::Keep && !piomp, "--enforce"),
        (options.wake != Switch::Keep, "--wake"),
        (options.checkpoint != Switch::Keep, "--checkpoint"),
        (options.passive_claims != Switch::Keep, "--passive-claims"),
        (
            options.machine_status != Switch::Keep && !piomp,
            "--machine-status",
        ),
        (options.stop_warn != Switch::Keep, "--stop-warn"),
        (options.stop_mail != Switch::Keep, "--stop-mail"),
        (options.reply_note != Switch::Keep, "--reply-note"),
        (options.wake_inbox != Switch::Keep, "--wake-inbox"),
        (options.pre_edit_warn != Switch::Keep, "--pre-edit-warn"),
        (options.pre_edit_claims != Switch::Keep, "--pre-edit-claims"),
        (
            options.ensure_receivers != Ensure::Keep,
            "--ensure-receivers",
        ),
    ];
    set.iter().find(|(on, _)| *on).map(|(_, flag)| *flag)
}

/// Write a settings file whole or not at all, keeping its mode (#1722); see `atomic`. `read_then` is what the plan
/// was built from; a file that differs now is not written (#2387).
pub(crate) fn write_settings(
    path: &Path,
    read_then: &Option<Value>,
    text: &str,
    io: &mut Io,
) -> anyhow::Result<()> {
    ensure_unchanged(path, read_then)?;
    atomic::write_keeping_mode(path, &format!("{text}\n"))?;
    writeln!(io.out, "wrote {}", shown_path(path))?;
    Ok(())
}

/// What `init --uninstall` would do to one settings file.
struct Removal {
    label: &'static str,
    path: PathBuf,
    /// The file as it is, and as it would be; `None` when there is no file or no klatch hook in it.
    change: Option<(Value, Value)>,
}

/// Run `init`: choose scope and board (asking unless `--yes`), show each diff, write only on a yes.
pub fn run(options: &Options, io: &mut Io, places: &Places) -> anyhow::Result<()> {
    if options.codex {
        return crate::init_codex::run(options, io, places);
    }
    if let Some(harness) = options.harness {
        return crate::init_pi_omp::run(harness, options, io, places);
    }
    if options.wake == Switch::On {
        bail!(
            "--wake is retired: its watcher stopped after 3500 s. Use --wake-inbox ({}); `klatch init --no-wake` removes an installed wake hook",
            claude_version::WAKE_INBOX_NEEDS
        );
    }
    if options.uninstall {
        return uninstall(options, io, places);
    }
    if options.wake_inbox == Switch::On {
        claude_version::check().map_err(|why| anyhow::anyhow!("{why}; nothing was written"))?;
        writeln!(io.out, "note: {}", claude_version::WAKE_INBOX_NEEDS)?;
    }
    let bin = places
        .bin
        .to_str()
        .context("the path of this binary is not valid text")?;
    let mut choices = io.choose(options)?;
    // the command is checked (and a link resolved) before anything is read or written
    choices.ensure = choices
        .ensure
        .resolved(places.project_dir, places.bin)
        .map_err(|e| anyhow::anyhow!("--ensure-receivers: {e}; nothing was written"))?;
    let channel = options
        .channel
        .as_ref()
        .map(|req| channel::resolve(req, io, options, places))
        .transpose()?;
    choices.channel_name = channel.as_ref().map(|c| c.name.clone());
    // Read and merge everything first: a file that cannot be read stops the whole run before anything is written.
    let mut plans = targets(choices.scope, places)?
        .into_iter()
        .map(|(label, path)| plan(label, path, bin, &choices))
        .collect::<anyhow::Result<Vec<_>>>()?;
    if let Some(name) = &choices.channel_name
        && choices.scope == Scope::User
    {
        // hooks go to the user file only; the seat name still belongs to this project
        plans.push(channel::env_only_plan(places, name)?);
    }
    let note = reply_note::note_plan(
        options.reply_note,
        options.yes,
        choices.scope,
        places.project_dir,
    )?;
    scope::announce(choices.scope, places, io)?;
    for plan in plans {
        apply(plan, options.yes, io)?;
    }
    if let Some(resolved) = &channel {
        channel::register(resolved, options.yes, io)?;
    }
    if let Some(note) = note {
        reply_note::write_note(note, options.yes, io)?;
    }
    write!(
        io.out,
        "\n{}",
        next_steps(std::env::var_os("KLATCH_HOME").as_deref(), places.home)
    )?;
    if channel.is_some() {
        let inbox = channel::has_inbox_wake(places);
        write!(io.out, "\n{}", channel::launch_text(inbox))?;
    }
    Ok(())
}

/// What `init` ends with (DESIGN section 21): where klatch keeps its data, shown as data and never created or
/// changed here, and the check to run next. A set `KLATCH_HOME` wins over `~/.klatch`, as it does for the store.
pub(crate) fn next_steps(klatch_home: Option<&std::ffi::OsStr>, home: Option<&Path>) -> String {
    let data = match (klatch_home, home) {
        (Some(dir), _) => shown_path(Path::new(dir)),
        (None, Some(home)) => shown_path(&home.join(".klatch")),
        (None, None) => "~/.klatch".to_string(),
    };
    format!(
        "klatch keeps its data in {data} (set KLATCH_HOME to move it; init neither creates nor changes it).\nCheck the install with `klatch doctor`; it only reads.\nIf no admin passphrase is set yet, set it yourself in a terminal: `klatch admin init-passphrase`.\n"
    )
}

mod atomic;
pub mod channel;
#[cfg(test)]
mod channel_tests;
pub(crate) mod claude_version;
mod diff;
mod ensure;
mod flags;
mod hooks;
mod optional;
#[cfg(test)]
mod output_tests;
#[cfg(test)]
mod path_echo_tests;
mod pre_edit;
mod prompt;
use prompt::SCOPE_QUESTION;
#[cfg(test)]
mod recheck_tests;
mod removal;
mod reply_note;
mod scope;
#[cfg(test)]
mod scope_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wake_inbox_tests;
pub use diff::*;
pub use ensure::*;
pub use flags::*;
pub use hooks::*;
pub use optional::*;
pub use pre_edit::*;
pub(crate) use prompt::colour;
pub use prompt::fancy_terminal;
use removal::uninstall;
pub use removal::*;

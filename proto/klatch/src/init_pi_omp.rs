//! `klatch init --harness pi|omp` (#3081): put the Pi and omp extension (`assets/pi-omp/klatch.ts`, built into this binary)
//! where the harness loads it. Two places only, chosen by the user: the user scope (`~/.pi/agent/extensions` or
//! `~/.omp/agent/extensions`) or an explicit directory the launcher loads with `-e PATH`. Never a project: omp loads a
//! project's `.omp/extensions` with no trust prompt, and Pi skips untrusted project resources when headless (owner decision
//! on #3081, 2026-12-18). The file is shown before it is written, a copy klatch did not write is never replaced, and
//! `--uninstall` removes only klatch's own copy. Nothing is read from the harness's directories except the one file.

use crate::init::{self, Io, Options, Places, Switch};
use anyhow::{Context, bail};
use klatch::domain::shown_path;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The extension this binary carries (one file for both harnesses).
const EXTENSION: &str = include_str!("../assets/pi-omp/klatch.ts");

/// The first words of every copy klatch has written; a file without them is someone else's.
const MARKER: &str = "// klatch extension for Pi and omp";

/// The one line of the extension that says whether claim enforcement is on without `KLATCH_ENFORCE` (#3194).
const ENFORCE_OFF: &str = "const ENFORCE_BY_DEFAULT = false;";
const ENFORCE_ON: &str = "const ENFORCE_BY_DEFAULT = true;";

/// The start of the line of the installed copy that says how many directories the install made above it.
const MADE: &str = "// klatch init made this many of the directories above this file: ";
/// A bound on what that line can ask `--uninstall` to remove; only empty directories ever go.
const MADE_MAX: usize = 8;

/// The same for activity events (#3080), chosen with `--machine-status`.
const ACTIVITY_OFF: &str = "const ACTIVITY_BY_DEFAULT = false;";
const ACTIVITY_ON: &str = "const ACTIVITY_BY_DEFAULT = true;";
/// What the prompt says before it asks (owner addition on #3081); `init --help` says the same at `--enforce`.
const ENFORCEMENT: &str = "Claim enforcement: with it on, an edit or write of a file or scope another member holds a claim on is blocked; with it off the edit goes through, with no warning from this extension.
Cost: a handler runs before each edit. In omp it disables speculative subagent launch, and omp fails a handler closed after 30 s. klatch stops its own check after 3 s (Pi has no limit of its own) and then lets the edit through.
It is off by default. Turn it on or off later with init --harness pi|omp --enforce or --no-enforce, or for one run with KLATCH_ENFORCE=1 or KLATCH_ENFORCE=0.";

/// The file name the harness loads.
const FILE: &str = "klatch.ts";

/// The harnesses the extension runs under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Harness {
    Pi,
    Omp,
}

impl Harness {
    fn dir_name(self) -> &'static str {
        match self {
            Harness::Pi => ".pi",
            Harness::Omp => ".omp",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Harness::Pi => "pi",
            Harness::Omp => "omp",
        }
    }

    /// Whether an `x.y.z` is one of the versions the extension was tested on.
    fn is_tested(self, v: (u32, u32, u32)) -> bool {
        match self {
            Harness::Pi => (v.0, v.1) == (1, 10),
            Harness::Omp => v == (19, 7, 0),
        }
    }

    /// The versions the extension was tested on (#3077); a harness outside them is not promised.
    fn tested_on(self) -> &'static str {
        match self {
            Harness::Pi => "Pi 1.10.0 (the 1.10 line)",
            Harness::Omp => "omp 19.7.0",
        }
    }
}

/// The first `x.y.z` in a `--version` answer (`1.10.0`, `omp/19.7.0`); `None` when it says no version.
fn version_in(text: &str) -> Option<(u32, u32, u32)> {
    text.split_whitespace().find_map(|word| {
        let word = word.rsplit('/').next()?.trim_start_matches('v');
        let mut parts = word.split('.');
        let v = (
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
        );
        parts.next().is_none().then_some(v)
    })
}

/// Stop before anything is written when the harness on `PATH` is a version the extension was not tested on, unless
/// `--force`. No harness on `PATH`, or an answer that is no version, goes on: the launcher may run another one.
fn check_version(harness: Harness, force: bool, io: &mut Io) -> anyhow::Result<()> {
    let Some(v) = crate::init::claude_version::asked(match harness {
        Harness::Pi => Command::new("pi"),
        Harness::Omp => Command::new("omp"),
    })
    .and_then(|t| version_in(&t)) else {
        return Ok(());
    };
    if harness.is_tested(v) {
        return Ok(());
    }
    let why = format!(
        "the {} on PATH is {}.{}.{}, and the extension was tested on {}",
        harness.word(),
        v.0,
        v.1,
        v.2,
        harness.tested_on()
    );
    if !force {
        bail!("{why}; nothing was written (--force installs it anyway)");
    }
    writeln!(io.out, "warning: {why}; installing because of --force")?;
    Ok(())
}

/// How many of the directories above `path` do not exist yet.
fn missing_above(path: &Path) -> usize {
    path.ancestors()
        .skip(1)
        .take_while(|d| !d.as_os_str().is_empty() && !d.exists())
        .count()
        .min(MADE_MAX)
}

/// The count an installed copy records, zero for one from before it was recorded.
fn made_by(text: &str) -> usize {
    text.lines()
        .find_map(|line| line.strip_prefix(MADE)?.parse().ok())
        .unwrap_or(0)
        .min(MADE_MAX)
}

/// Whether a file is a copy klatch wrote (this one or an older release's).
fn is_klatchs(text: &str) -> bool {
    text.starts_with(MARKER)
}

/// Whether the copy to write has enforcement on: the flag, else what klatch's installed copy says, asked about when the
/// run asks questions (the installed setting is the default answer, so a plain yes changes nothing).
fn enforcement(options: &Options, existing: Option<&str>, io: &mut Io) -> anyhow::Result<bool> {
    let installed = existing.is_some_and(|text| text.lines().any(|line| line == ENFORCE_ON));
    match options.enforce {
        Switch::On => Ok(true),
        Switch::Off => Ok(false),
        Switch::Keep if options.yes => Ok(installed),
        Switch::Keep => {
            writeln!(io.out, "{ENFORCEMENT}")?;
            io.ask("Turn claim enforcement on?", installed)
        }
    }
}

/// Where the file goes, asking when no flag said.
fn destination(
    harness: Harness,
    options: &Options,
    io: &mut Io,
    places: &Places,
) -> anyhow::Result<(PathBuf, bool)> {
    let user_file = |places: &Places| -> anyhow::Result<PathBuf> {
        let home = places.home.context(
            "HOME is not set, so the user scope cannot be found; use --extension-dir DIR",
        )?;
        Ok(home
            .join(harness.dir_name())
            .join("agent")
            .join("extensions")
            .join(FILE))
    };
    if let Some(dir) = &options.extension_dir {
        return Ok((dir.join(FILE), true));
    }
    match options.scope {
        Some(init::Scope::User) => return Ok((user_file(places)?, false)),
        Some(_) => bail!(
            "the extension is never in a project (omp loads a project's extensions with no trust prompt): use --scope user or --extension-dir DIR"
        ),
        None => {}
    }
    if options.yes {
        bail!(
            "init --harness {} --yes asks nothing, so it needs --scope user or --extension-dir DIR",
            harness.word()
        );
    }
    write!(
        io.out,
        "Install the extension in the user scope or an explicit path you load with -e? Say user (~/{}/agent/extensions) or path: ",
        harness.dir_name()
    )?;
    io.out.flush()?;
    let mut line = String::new();
    io.input.read_line(&mut line)?;
    match line.trim().to_ascii_lowercase().as_str() {
        "" | "user" => Ok((user_file(places)?, false)),
        "path" => {
            write!(io.out, "Directory to put {FILE} in: ")?;
            io.out.flush()?;
            let mut dir = String::new();
            io.input.read_line(&mut dir)?;
            let dir = dir.trim();
            if dir.is_empty() {
                bail!("no directory given; nothing was written");
            }
            Ok((Path::new(dir).join(FILE), true))
        }
        other => bail!(
            "unknown answer \"{}\": say user or path",
            klatch::domain::shown(other)
        ),
    }
}

/// Run `init --harness`: choose the place, show what is written, write on a yes (or `--yes`).
pub fn run(
    harness: Harness,
    options: &Options,
    io: &mut Io,
    places: &Places,
) -> anyhow::Result<()> {
    if let Some(flag) = init::claude_only_flag(options, true) {
        bail!(
            "{flag} is for Claude Code's settings; with --harness klatch writes only the extension file"
        );
    }
    let (path, by_path) = destination(harness, options, io, places)?;
    let existing = read_existing(&path)?;
    if options.uninstall {
        return uninstall(&path, existing, options, io);
    }
    if existing.as_deref().is_some_and(|text| !is_klatchs(text)) {
        bail!(
            "{} exists and was not written by klatch; nothing was written",
            shown_path(&path)
        );
    }
    let (wanted, chosen) = wanted(&path, existing.as_deref(), options, io)?;
    let installed = Installed { by_path, ..chosen };
    if existing.as_deref() == Some(wanted.as_str()) {
        writeln!(io.out, "already installed: {}", shown_path(&path))?;
        return after(harness, &path, installed, io);
    }
    check_version(harness, options.force, io)?;
    let what = if existing.is_some() {
        "Replace klatch's copy of the extension at"
    } else {
        "Write the klatch extension (a thin shell around this binary; it holds no credential) to"
    };
    let question = format!("{what} {} ({} bytes)?", shown_path(&path), wanted.len());
    if !options.yes && !io.ask(&question, true)? {
        writeln!(io.out, "nothing written")?;
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", shown_path(parent)))?;
    }
    init::write_whole(&path, &wanted)?;
    writeln!(io.out, "wrote {}", shown_path(&path))?;
    after(harness, &path, installed, io)
}

/// The text of the file at `path`, or none when there is no file.
fn read_existing(path: &Path) -> anyhow::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => bail!("{}: {e}; nothing was written", shown_path(path)),
    }
}

/// How the copy was installed, as the words after an install say it.
#[derive(Clone, Copy)]
struct Installed {
    by_path: bool,
    enforce: bool,
    activity: bool,
}

/// The copy to write at `path` and the choices in it (`by_path` is the caller's to set).
fn wanted(
    path: &Path,
    existing: Option<&str>,
    options: &Options,
    io: &mut Io,
) -> anyhow::Result<(String, Installed)> {
    let enforce = enforcement(options, existing, io)?;
    let mut wanted = EXTENSION.to_string();
    if enforce {
        wanted = wanted.replacen(ENFORCE_OFF, ENFORCE_ON, 1);
    }
    // no question: it is off unless the flag, now or at an earlier install, asked for it
    let activity = match options.machine_status {
        Switch::On => true,
        Switch::Off => false,
        Switch::Keep => existing.is_some_and(|text| text.lines().any(|line| line == ACTIVITY_ON)),
    };
    if activity {
        wanted = wanted.replacen(ACTIVITY_OFF, ACTIVITY_ON, 1);
    }
    let made = existing.map_or_else(|| missing_above(path), made_by);
    if made > 0 {
        wanted = format!("{wanted}{MADE}{made}\n");
    }
    let chosen = Installed {
        by_path: false,
        enforce,
        activity,
    };
    Ok((wanted, chosen))
}

/// What to do next, said after an install: how it is loaded, what it needs, what it has not been tested on.
fn after(
    harness: Harness,
    path: &Path,
    Installed {
        by_path,
        enforce,
        activity,
    }: Installed,
    io: &mut Io,
) -> anyhow::Result<()> {
    if by_path {
        writeln!(
            io.out,
            "Load it from the launcher with: -e {}",
            shown_path(path)
        )?;
    } else {
        writeln!(
            io.out,
            "{} loads it from its user extensions directory at the next start.",
            harness.word()
        )?;
    }
    writeln!(
        io.out,
        "The launcher sets KLATCH_NAME (the member; without it the extension does nothing), and optionally KLATCH_ROOM, KLATCH_TASK and KLATCH_BIN."
    )?;
    writeln!(
        io.out,
        "Tested on {}. {} is not verified until a person has run it live; klatch never installs this into a project.",
        harness.tested_on(),
        harness.word()
    )?;
    writeln!(
        io.out,
        "Text klatch gives {} is sent to its model provider and saved in plaintext in its session file: do not use it with sealed rooms (SECURITY.md).",
        harness.word()
    )?;
    let state = if enforce {
        "on: an edit of a path another member holds is blocked (--no-enforce or KLATCH_ENFORCE=0 turns it off)"
    } else {
        "off: --enforce or KLATCH_ENFORCE=1 turns it on"
    };
    writeln!(
        io.out,
        "Claim enforcement is {state}. Unverified in a live session."
    )?;
    let state = if activity {
        "on: turn and tool call events are recorded, never their content (--no-machine-status or KLATCH_MACHINE_STATUS=0 turns it off)"
    } else {
        "off: --machine-status or KLATCH_MACHINE_STATUS=1 turns it on"
    };
    writeln!(io.out, "Activity events are {state}.")?;
    Ok(())
}

fn uninstall(
    path: &Path,
    existing: Option<String>,
    options: &Options,
    io: &mut Io,
) -> anyhow::Result<()> {
    let Some(text) = existing else {
        writeln!(io.out, "no klatch extension at {}", shown_path(path))?;
        return Ok(());
    };
    if !is_klatchs(&text) {
        writeln!(
            io.out,
            "{} was not written by klatch; left alone",
            shown_path(path)
        )?;
        return Ok(());
    }
    let question = format!("Remove {}?", shown_path(path));
    if !options.yes && !io.ask(&question, true)? {
        writeln!(io.out, "nothing removed")?;
        return Ok(());
    }
    std::fs::remove_file(path).with_context(|| format!("cannot remove {}", shown_path(path)))?;
    writeln!(io.out, "removed {}", shown_path(path))?;
    remove_made(path, made_by(&text));
    Ok(())
}

/// The directories the install made above `path`, as long as nothing else has been put in them.
fn remove_made(path: &Path, made: usize) {
    for dir in path.ancestors().skip(1).take(made) {
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
    }
}

//! `init --channel` (#2784): registers the klatch channel MCP server with Claude Code. klatch never edits Claude Code's
//! own files (`~/.claude.json` holds credentials): it shows the exact `claude mcp add` command and, only after the same
//! kind of explicit consent as every other init step, runs it through the `claude` CLI. The channel server and the hooks
//! must be one member, so the entry sets `KLATCH_NAME` to a seat name and init sets `env.KLATCH_NAME` to the same name
//! in the project's settings (without a name `klatch-server channel` exits at once and Claude Code only shows
//! `Failed to connect`). The wake hook is left as it is: the channel and the wake watcher share one wake cursor, so a
//! message is announced once by whichever fires first.

use super::optional::has_wake_inbox_hook;
use super::*;
use std::time::Duration;

/// Where Claude Code keeps the MCP entry (`claude mcp add --scope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum McpScope {
    Local,
    Project,
    User,
}

impl McpScope {
    const ALL: [McpScope; 3] = [McpScope::Local, McpScope::Project, McpScope::User];

    fn word(self) -> &'static str {
        match self {
            McpScope::Local => "local",
            McpScope::Project => "project",
            McpScope::User => "user",
        }
    }
}

/// What `--channel` asked for.
#[derive(Debug, Clone)]
pub struct Request {
    pub scope: Option<McpScope>,
    /// The seat name (`--name`); default is the repository directory name made safe.
    pub name: Option<String>,
    /// Only print the command; never run `claude`.
    pub print: bool,
    /// Whether standard input is a terminal (the scope may be asked only then).
    pub interactive: bool,
    /// The `claude` binary on PATH, if any.
    pub claude: Option<PathBuf>,
    /// The `KLATCH_HOME` the entry carries.
    pub klatch_home: Option<PathBuf>,
}

/// What is decided before anything is written.
pub(super) struct Resolved {
    pub(super) name: String,
    scope: McpScope,
    argv: Vec<String>,
    print: bool,
    claude: Option<PathBuf>,
}

/// A seat name is 1 to 40 characters of `[A-Za-z0-9._-]`.
pub(super) fn valid_seat_name(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The directory name made a valid seat name: other characters become `-`, at most 40 are kept.
pub(super) fn default_name(project_dir: &Path) -> String {
    let base = project_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    if name.is_empty() {
        "klatch".to_string()
    } else {
        name
    }
}

/// `s` as one shell word.
fn quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The arguments after `claude`.
fn argv(scope: McpScope, home: &str, name: &str, server: &str) -> Vec<String> {
    let mut v: Vec<String> = [
        "mcp",
        "add",
        "--scope",
        scope.word(),
        "--transport",
        "stdio",
        "klatch",
        "-e",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.push(format!("KLATCH_HOME={home}"));
    v.push("-e".into());
    v.push(format!("KLATCH_NAME={name}"));
    v.push("--".into());
    v.push(server.into());
    v.push("channel".into());
    v
}

fn shown_command(argv: &[String]) -> String {
    let words: Vec<String> = argv.iter().map(|a| quote(a)).collect();
    format!("claude {}", words.join(" "))
}

fn text_of(path: &Path) -> anyhow::Result<String> {
    let s = path
        .to_str()
        .context("a path in the claude command is not valid text")?;
    if s.chars().any(char::is_control) {
        bail!("a path in the claude command holds a control character");
    }
    Ok(s.to_string())
}

const MCP_SCOPE_QUESTION: prompt::Choice = prompt::Choice {
    title: "Where should Claude Code keep the channel entry? The channel wakes an idle session. [local]",
    options: &[
        ("local", "only you, this directory"),
        ("project", "shared with others through .mcp.json"),
        ("user", "all your projects"),
    ],
};

impl Io<'_> {
    fn choose_mcp_scope(&mut self) -> anyhow::Result<McpScope> {
        match self.pick(&MCP_SCOPE_QUESTION)?.as_str() {
            "" | "local" => Ok(McpScope::Local),
            "project" => Ok(McpScope::Project),
            "user" => Ok(McpScope::User),
            other => bail!(
                "unknown scope \"{}\": say local, project or user",
                klatch::domain::shown(other)
            ),
        }
    }
}

/// Decide the name, scope and command; refuse (printing the exact commands) when the scope is unknown and cannot be
/// asked. Nothing is written here.
pub(super) fn resolve(
    req: &Request,
    io: &mut Io,
    options: &Options,
    places: &Places,
) -> anyhow::Result<Resolved> {
    let name = req
        .name
        .clone()
        .unwrap_or_else(|| default_name(places.project_dir));
    if !valid_seat_name(&name) {
        bail!("--name must be 1-40 characters of [A-Za-z0-9._-]; nothing was written");
    }
    let server = places.bin.parent().map_or_else(
        || PathBuf::from("klatch-server"),
        |d| d.join("klatch-server"),
    );
    // An entry naming a missing program only shows as `Failed to connect`, later (#3495).
    if server.is_absolute() && !is_executable(&server) {
        bail!(
            "the channel server is not at {} (or is not executable), so the entry could not start; install klatch-server beside klatch (install/install.sh installs both), or run init without --channel; nothing was written",
            super::shown_path(&server)
        );
    }
    let server = text_of(&server)?;
    let home = match (&req.klatch_home, places.home) {
        (Some(h), _) => h.clone(),
        (None, Some(h)) => h.join(".klatch"),
        (None, None) => PathBuf::from("~/.klatch"),
    };
    let home = text_of(&home)?;
    let scope = match req.scope {
        Some(s) => s,
        None if req.interactive && !options.yes => io.choose_mcp_scope()?,
        None => {
            writeln!(
                io.out,
                "The channel entry needs a scope. Choose one and run its command yourself, or run `klatch init --channel=local|project|user`:"
            )?;
            for s in McpScope::ALL {
                writeln!(
                    io.out,
                    "  {}",
                    shown_command(&argv(s, &home, &name, &server))
                )?;
            }
            write!(io.out, "{OMP_NOTE}")?;
            bail!(
                "init --channel needs a scope here: pass --channel=local, --channel=project or --channel=user; nothing was written"
            );
        }
    };
    Ok(Resolved {
        argv: argv(scope, &home, &name, &server),
        name,
        scope,
        print: req.print,
        claude: req.claude.clone(),
    })
}

/// Set `env.KLATCH_NAME`, so the hooks act as the member the channel server does.
pub(super) fn set_env_name(settings: &mut Value, name: &str) -> Result<(), String> {
    let obj = settings
        .as_object_mut()
        .ok_or("the settings are not an object")?;
    let env = obj.entry("env").or_insert_with(|| json!({}));
    let env = env.as_object_mut().ok_or("\"env\" is not an object")?;
    env.insert("KLATCH_NAME".into(), json!(name));
    Ok(())
}

/// omp reads a project `.mcp.json`, which is where `--scope project` puts the entry (#3086).
const OMP_NOTE: &str = "Note: omp also loads .mcp.json, so an omp session in this repository would start the project-scope server as this same member, sharing its read position. --channel=local avoids that.\n";

/// What a person needs to start a session with the channel, ending with the command (#3481). `inbox` is whether the
/// inbox wake hook is installed: without it a session started without the flag is not woken (#3480).
pub(super) fn launch_text(inbox: bool) -> String {
    let without = if inbox {
        "A session started without the flag is still woken by the inbox wake hook."
    } else {
        "A session started without the flag is not woken: it sees mail at its next prompt or tool call\n(`klatch init --wake-inbox` adds a wake for it)."
    };
    format!(
        "The channel needs a claude.ai or Console login and an interactive session (not -p); DO_NOT_TRACK=1 turns\nchannels off. {without}\nCheck it with `claude mcp list` (a failing server shows there, not in the session).\n\nNext, start Claude Code with the channel, at every launch:\n  DO_NOT_TRACK=0 claude --dangerously-load-development-channels server:klatch\n"
    )
}

/// Whether a settings file of this project or of the user holds the inbox wake hook. A file that cannot be read
/// counts as holding none, so the text never promises a wake that may not be there.
pub(super) fn has_inbox_wake(places: &Places) -> bool {
    let Ok(files) = super::targets(Scope::Both, places) else {
        return false;
    };
    files.iter().any(|(_, path)| {
        let settings = read_settings(path).ok().flatten();
        settings.as_ref().is_some_and(has_wake_inbox_hook)
    })
}

/// After the settings are written: show the command and run it on consent.
pub(super) fn register(r: &Resolved, yes: bool, io: &mut Io) -> anyhow::Result<()> {
    let cmd = shown_command(&r.argv);
    writeln!(
        io.out,
        "Channel entry (scope {}), member {}:\n  {cmd}",
        r.scope.word(),
        r.name
    )?;
    if r.scope == McpScope::Project {
        write!(io.out, "{OMP_NOTE}")?;
    }
    let claude = match (&r.claude, r.print) {
        (_, true) => None,
        (None, false) => {
            writeln!(
                io.out,
                "`claude` is not on PATH, so run the command above yourself."
            )?;
            None
        }
        (Some(c), false) => Some(c),
    };
    if let Some(claude) = claude {
        if yes || io.ask("Run it with the claude CLI?", false)? {
            run_claude(claude, &r.argv, io)?;
        } else {
            writeln!(io.out, "skipped; run the command above yourself")?;
        }
    }
    Ok(())
}

fn run_claude(claude: &Path, argv: &[String], io: &mut Io) -> anyhow::Result<()> {
    let (claude, args) = (claude.to_path_buf(), argv.to_vec());
    let out = klatch::sync::within(Duration::from_secs(60), move || {
        claude_command(&claude)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
    })
    .context("claude mcp add did not finish in 60 seconds")?
    .context("could not run claude")?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        bail!(
            "claude mcp add failed ({}): {}",
            klatch::domain::shown(out.status.to_string()),
            klatch::domain::shown(klatch::domain::flat(why.trim()))
        );
    }
    writeln!(io.out, "claude mcp add: ok")?;
    Ok(())
}

/// The first executable file called `name` in a PATH value.
pub fn find_on_path(name: &str, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

/// Whether `p` is a file (links followed) with an execute bit.
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The project settings with only `env.KLATCH_NAME` set (#2784), for a run whose hooks go to the user file.
pub(super) fn env_only_plan(places: &Places, name: &str) -> anyhow::Result<Plan> {
    let path = places
        .project_dir
        .join(".claude")
        .join("settings.local.json");
    let existing = read_settings(&path)?;
    let mut merged = existing.clone().unwrap_or_else(|| json!({}));
    channel::set_env_name(&mut merged, name).map_err(|_| {
        anyhow::anyhow!(
            "{}: the settings are not an object, or \"env\" is not; nothing was written",
            shown_path(&path)
        )
    })?;
    Ok(Plan {
        label: "project",
        path,
        existing,
        merged,
    })
}

/// The one place the `claude` CLI is started (init and doctor): the program is the literal name `claude`, looked up on
/// a PATH that begins with the directory it was found in, so the binary run is the one `find_on_path` found.
pub(crate) fn claude_command(found: &Path) -> std::process::Command {
    let mut paths: Vec<PathBuf> = found.parent().map(Path::to_path_buf).into_iter().collect();
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut cmd = std::process::Command::new("claude");
    if let Ok(joined) = std::env::join_paths(paths) {
        cmd.env("PATH", joined);
    }
    cmd
}

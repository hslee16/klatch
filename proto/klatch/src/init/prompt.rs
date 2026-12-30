//! How `init` asks on a terminal (#3482): arrow-key menus and yes/no questions drawn by `dialoguer`, in colour unless
//! `NO_COLOR` is set. Anywhere else the questions are plain lines, read from standard input (see `Io::ask`).

use std::io::{IsTerminal as _, Write};

use dialoguer::console::Term;
use dialoguer::theme::{ColorfulTheme, SimpleTheme, Theme};
use dialoguer::{Confirm, Select};

/// A question with a fixed set of answers; the first is the default. Each option is the word that answers it and what
/// it means.
pub(crate) struct Choice {
    pub(crate) title: &'static str,
    pub(crate) options: &'static [(&'static str, &'static str)],
}

/// Where the hooks go (#1416: the default stays `project`, the recommendation is `user`).
pub(crate) const SCOPE_QUESTION: Choice = Choice {
    title: "Where should klatch install its hooks? [project]; user is recommended (every worktree)",
    options: &[
        (
            "project",
            "this directory only (.claude/settings.local.json)",
        ),
        (
            "user",
            "all your projects, new worktrees and headless workers (~/.claude/settings.json)",
        ),
        ("both", "both files"),
    ],
};

/// Whether both ends are a terminal that can draw a menu.
pub fn fancy_terminal() -> bool {
    std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::env::var_os("TERM").is_none_or(|t| t != "dumb")
}

/// Whether to colour: on a terminal, unless `NO_COLOR` is set to anything but the empty string.
pub(crate) fn colour() -> bool {
    std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
}

fn theme() -> Box<dyn Theme> {
    if colour() {
        Box::new(ColorfulTheme::default())
    } else {
        Box::new(SimpleTheme)
    }
}

/// A yes or no question. Escape means no, whatever the default: a question that was left is not a consent.
pub(crate) fn confirm(question: &str, default_yes: bool) -> anyhow::Result<bool> {
    let theme = theme();
    let _cursor = cursor::ShownAfterInterrupt::new();
    let answer = Confirm::with_theme(theme.as_ref())
        .with_prompt(question)
        .default(default_yes)
        .interact_on_opt(&Term::stdout())?;
    Ok(answer.unwrap_or(false))
}

/// A menu of `q`, starting on its first option; returns that option's word. Leaving it without a choice stops `init`.
pub(crate) fn select(out: &mut dyn Write, q: &Choice) -> anyhow::Result<String> {
    out.flush()?;
    let items: Vec<String> = q
        .options
        .iter()
        .map(|(word, means)| format!("{word}: {means}"))
        .collect();
    let theme = theme();
    let _cursor = cursor::ShownAfterInterrupt::new();
    let picked = Select::with_theme(theme.as_ref())
        .with_prompt(q.title)
        .items(&items)
        .default(0)
        .interact_on_opt(&Term::stdout())?;
    let Some(at) = picked else {
        anyhow::bail!("no choice was made; nothing was written");
    };
    Ok(q.options[at].0.to_string())
}

/// `dialoguer` hides the cursor while a menu is open, and Ctrl-C there raises SIGINT before it can show it again.
mod cursor {
    const SHOW: &[u8] = b"\x1b[?25h";

    extern "C" fn show_then_die(signal: libc::c_int) {
        // only async-signal-safe calls: write, signal and raise
        // SAFETY: the buffer is a constant, and all three calls are async-signal-safe
        unsafe {
            libc::write(libc::STDOUT_FILENO, SHOW.as_ptr().cast(), SHOW.len());
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }

    /// While this lives, an interrupt shows the cursor before it ends the process.
    pub(super) struct ShownAfterInterrupt(libc::sighandler_t);

    impl ShownAfterInterrupt {
        pub(super) fn new() -> Self {
            let handler = show_then_die as extern "C" fn(libc::c_int) as libc::sighandler_t;
            // SAFETY: the handler is async-signal-safe and has the signature `signal` expects
            Self(unsafe { libc::signal(libc::SIGINT, handler) })
        }
    }

    impl Drop for ShownAfterInterrupt {
        fn drop(&mut self) {
            // SAFETY: restores what `signal` returned in `new`
            unsafe {
                libc::signal(libc::SIGINT, self.0);
            }
        }
    }
}

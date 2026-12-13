//! The one place `klatch doctor` starts the program a channel entry names (#2784), for `channel --check` only. It runs the
//! path from the entry only when it is absolute and the file is called `klatch-server`, with a bounded time and output
//! discarded except one line, so a hand-edited entry cannot make doctor run any other program.

use klatch::sync::within;
use std::path::Path;
use std::time::Duration;

/// Run `COMMAND channel --check` with `env` added; `None` when the command is not an absolute path to a file called
/// `klatch-server`, did not run, or did not finish in `limit`.
pub(super) fn dry_start(
    command: &str,
    env: Vec<(String, String)>,
    limit: Duration,
) -> Option<std::io::Result<std::process::Output>> {
    let path = Path::new(command);
    if !path.is_absolute() || path.file_name()? != "klatch-server" {
        return None;
    }
    let program = path.to_path_buf();
    within(limit, move || {
        std::process::Command::new(program)
            .args(["channel", "--check"])
            .envs(env)
            .stdin(std::process::Stdio::null())
            .output()
    })
}

//! `klatch stats --scope` (#3067): the counts of the rooms a stats credential lists, through the daemon. It opens no
//! store: the credential's bundle holds no key.

use anyhow::{Result, bail};
use std::path::PathBuf;

pub(crate) fn run(socket: Option<PathBuf>, room: Option<&str>, json: bool) -> Result<()> {
    let Some(socket) = klatch::gateway_cli::socket_path(socket) else {
        bail!(
            "klatch stats --scope reads through the gateway: set KLATCH_SOCKET to the socket of `klatch-server daemon` \
             and KLATCH_IDENTITY_FILE to the bundle of a stats credential"
        );
    };
    let answer = klatch::gateway_cli::scope_stats(&socket, room)?;
    if json {
        println!("{}", answer["stats"]);
    } else {
        print!("{}", answer["text"].as_str().unwrap_or_default());
    }
    Ok(())
}

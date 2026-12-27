//! `klatch stats --scope` (#3067): one request with a stats credential, and no session.

use super::*;
use serde_json::{Value, json};

/// Ask the daemon at `socket` what the stats credential of the bundle at `KLATCH_IDENTITY_FILE` reads: `{stats, text}`.
/// The connection names nobody (no `identify`); the token travels in the one request, after the server's user id is
/// checked.
pub fn scope_stats(socket: &Path, room: Option<&str>) -> Result<Value> {
    let Some(path) = std::env::var_os("KLATCH_IDENTITY_FILE").filter(|p| !p.is_empty()) else {
        bail!("set KLATCH_IDENTITY_FILE to the bundle of a stats credential");
    };
    let bundle = crate::keys::Bundle::read(Path::new(&path))?;
    let mut client = Client::connect_socket(socket, &Identity::none())?;
    let answer = client.request(
        "stats_scope",
        json!({"member": bundle.member, "token": bundle.token.to_text().as_str(), "room": room}),
    );
    let _ = client.close();
    Ok(answer?)
}

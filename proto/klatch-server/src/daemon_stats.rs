//! The daemon's answer to a `stats_scope` first request (#3067): one response, then the connection ends. The
//! credential makes no principal and opens no session.

use super::*;
use klatch::gateway::STATS_FLOOR_DEFAULT_SECS;

/// The seconds a credential gets the same answer again: `KLATCH_STATS_FLOOR_SECS` of the daemon, else the default.
fn floor() -> i64 {
    std::env::var("KLATCH_STATS_FLOOR_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(STATS_FLOOR_DEFAULT_SECS)
}

/// The response frame to `stats_scope {member, token, room?}`. A refusal carries the gateway's reason, never the name
/// or the token.
pub(super) fn answer(id: String, params: &Value, backend: &SharedBackend) -> ServerFrame {
    let outcome = match (
        params.get("member").and_then(Value::as_str),
        params.get("token").and_then(Value::as_str),
        params.get("room"),
    ) {
        (Some(member), Some(token), room @ (None | Some(Value::Null | Value::String(_)))) => {
            backend
                .scope_stats(member, token, room.and_then(Value::as_str), floor())
                .map_err(|e| e.to_string())
        }
        _ => Err("stats_scope takes a member, a token and at most one room".into()),
    };
    let (ok, result, error) = match outcome {
        Ok(result) => (true, Some(result), None),
        Err(message) => (
            false,
            None,
            Some(ErrorBody {
                code: "stats.refused".into(),
                message,
            }),
        ),
    };
    ServerFrame::Response {
        v: PROTOCOL_VERSION,
        id,
        ok,
        result,
        error,
    }
}

//! The wire protocol (`serve --stdio`): request lines in, response lines out, one process for all of them.

use super::World;
use std::process::{Command, Stdio};

/// Run `c` with every request on its own line of standard input, from one process; the output lines come back. A
/// failing exit is the error `on_failure` makes of the trimmed standard error.
pub(super) fn pipe_requests(
    mut c: Command,
    requests: &[String],
    on_failure: impl Fn(&str) -> String,
) -> Result<Vec<String>, String> {
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("start serve: {e}"))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let writer = write_in_background(stdin, request_body(requests));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = writer.join();
    if !out.status.success() {
        return Err(on_failure(String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(output_lines(&out.stdout))
}

/// Every request followed by a newline, as one text.
fn request_body(requests: &[String]) -> String {
    requests.iter().map(|r| format!("{r}\n")).collect()
}

/// Write `body` to `stdin` from its own thread, so a process that answers while it reads never blocks on a full pipe.
fn write_in_background(
    mut stdin: std::process::ChildStdin,
    body: String,
) -> std::thread::JoinHandle<()> {
    use std::io::Write;
    std::thread::spawn(move || {
        let _ = stdin.write_all(body.as_bytes());
    })
}

/// The lines of a process's standard output.
fn output_lines(stdout: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .map(String::from)
        .collect()
}

/// One request line of the wire protocol.
fn request_line(id: usize, method: &str, params: serde_json::Value) -> String {
    serde_json::json!({"v": 1, "type": "request", "id": id.to_string(), "method": method, "params": params})
        .to_string()
}

impl World {
    /// Speak the wire protocol (`serve --stdio`) as member `who`: send the request lines, return the response
    /// lines. One process handles all of them, which is how a scenario seeds thousands of messages quickly.
    pub fn serve(&self, who: &str, requests: &[String]) -> Result<Vec<String>, String> {
        let c = self.command(who, &["serve", "--stdio"]);
        pipe_requests(c, requests, |stderr| format!("serve failed: {stderr}"))
    }

    /// Run `klatch serve --stdio --ssh-key <label>` the way an `authorized_keys` forced command does (#107), with a
    /// hostile environment: `KLATCH_NAME` names `hostile`. One process handles all the request lines; the response
    /// lines come back, or the error text when the process did not start or failed.
    pub fn serve_ssh(
        &self,
        label: &str,
        hostile: &str,
        requests: &[String],
    ) -> Result<Vec<String>, String> {
        let c = self.command(hostile, &["serve", "--stdio", "--ssh-key", label]);
        pipe_requests(c, requests, |stderr| stderr.to_string())
    }

    /// A `post` request line for the wire protocol.
    pub fn post_request(id: usize, room: &str, body: &str) -> String {
        request_line(id, "post", serde_json::json!({"room": room, "body": body}))
    }

    /// A `join` request line. A read does not make a room or its member row (#2339), so a scenario that wants a member
    /// of a room nobody has posted in yet joins it.
    pub fn join_request(id: usize, room: &str) -> String {
        request_line(id, "join", serde_json::json!({"room": room}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_post_request_names_the_room_and_the_body() {
        let line: serde_json::Value =
            serde_json::from_str(&World::post_request(7, "lobby", "hi")).unwrap();
        let want = serde_json::json!({"v": 1, "type": "request", "id": "7", "method": "post",
            "params": {"room": "lobby", "body": "hi"}});
        assert_eq!(line, want);
    }

    #[test]
    fn a_join_request_names_the_room() {
        let line: serde_json::Value =
            serde_json::from_str(&World::join_request(3, "lobby")).unwrap();
        let want = serde_json::json!({"v": 1, "type": "request", "id": "3", "method": "join",
            "params": {"room": "lobby"}});
        assert_eq!(line, want);
    }

    #[test]
    fn the_request_body_ends_every_request_with_a_newline() {
        assert_eq!(request_body(&["a".into(), "b".into()]), "a\nb\n");
        assert_eq!(request_body(&[]), "");
    }
}

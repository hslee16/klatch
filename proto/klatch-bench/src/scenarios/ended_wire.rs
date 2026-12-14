//! A worker's `serve --stdio` that stays up while a scenario ends its credential (#835, #2823, #2831).
//!
//! An idle session looks at its credential about once a second and, finding it ended, sends one refusal that answers
//! no request and then closes (#2502). A request written after that either lands before the close (and is answered by
//! its own response or by that refusal) or meets a closed pipe. Both are the same close, so the answer to a call is
//! its own response or the ending refusal; a write that fails does not fail the call, since the refusal is read
//! first. What still fails: a wire that ends with neither, no frame within the bound, and a frame the caller must
//! judge itself (`ok:true`, or a refusal that does not say how the credential ended).
use crate::World;
use std::io::{BufRead, BufReader, Write};
use std::process::Child;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// The longest a read waits for a frame; a wedged server fails the scenario rather than hanging it.
const WAIT: Duration = Duration::from_secs(20);

pub(super) struct EndedWire {
    child: Child,
    stdin: std::process::ChildStdin,
    frames: Receiver<String>,
    ended: Option<String>,
}

impl EndedWire {
    /// Start `serve --stdio` as the worker holding `bundle` and read its hello, which must say the worker is verified.
    pub(super) fn start(w: &World, bundle: &std::path::Path) -> Result<Self, String> {
        let mut child = w
            .spawn_worker_piped(bundle, &["serve", "--stdio"])
            .map_err(|e| format!("start serve: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let out = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let (lines, frames) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                if lines.send(line).is_err() {
                    break;
                }
            }
        });
        let hello = frames
            .recv_timeout(WAIT)
            .map_err(|e| format!("no hello: {e}"))?;
        super::has(&hello, "\"verified\"", "the wire did not verify the worker")?;
        Ok(Self {
            child,
            stdin,
            frames,
            ended: None,
        })
    }

    /// Send one request and return the frame that answers it: its own, or the refusal that ended the session.
    pub(super) fn call(
        &mut self,
        id: &str,
        method: &str,
        params: serde_json::Value,
    ) -> Result<String, String> {
        let req = serde_json::json!({"v": 1, "type": "request", "id": id, "method": method, "params": params});
        let mut wrote = Ok(());
        if self.ended.is_none() {
            wrote = writeln!(self.stdin, "{req}")
                .and_then(|()| self.stdin.flush())
                .map_err(|e| e.to_string());
        }
        loop {
            if let Some(line) = &self.ended {
                return Ok(line.clone());
            }
            let Ok(line) = self.frames.recv_timeout(WAIT) else {
                return Err(format!(
                    "the wire gave no answer to request {id} and no refusal before it ended (write: {wrote:?})"
                ));
            };
            let frame: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
            if frame["id"] == id || frame["request"] == id {
                return Ok(line);
            }
            if frame["type"] == "refusal" && frame["request"].is_null() {
                self.ended = Some(line);
            }
        }
    }

    /// Stop the server.
    pub(super) fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

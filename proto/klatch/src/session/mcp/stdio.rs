//! `notifications/cancelled` over standard input (#3307). A helper thread reads the input, so a cancel is seen while the
//! serving thread is inside a `klatch_wait`. Requests are still answered one at a time, in order.

use super::McpServer;
use crate::session::Backend;
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};

/// Lines read ahead of the serving thread. A client that sends more than this behind a running request is held by the
/// pipe, and a cancel behind them is seen only as they drain.
const READ_AHEAD: usize = 64;

/// The requests read and not yet answered, in order: the id, and whether the client has cancelled it.
#[derive(Default)]
struct Pending(Mutex<Vec<(Value, bool)>>);

impl Pending {
    fn with<T>(&self, f: impl FnOnce(&mut Vec<(Value, bool)>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether the oldest unanswered request (the one being served) is cancelled.
    fn current_cancelled(&self) -> bool {
        self.with(|p| p.first().is_some_and(|(_, cancelled)| *cancelled))
    }

    /// Note what a line means before it is queued. False for a cancel notification, which the server does not see.
    fn note(&self, line: &str) -> bool {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return true;
        };
        let method = message.get("method").and_then(Value::as_str);
        if method == Some("notifications/cancelled") && message.get("id").is_none() {
            let target = message.pointer("/params/requestId");
            // an id that names nothing pending (unknown, or already answered) is ignored
            self.with(|p| {
                for (id, cancelled) in p.iter_mut() {
                    *cancelled |= Some(&*id) == target;
                }
            });
            return false;
        }
        if let (Some(method), Some(id)) = (method, message.get("id")) {
            // the specification: `initialize` is never cancelled; no request then has a null id to match
            let id = if method == "initialize" {
                Value::Null
            } else {
                id.clone()
            };
            self.with(|p| p.push((id, false)));
        }
        true
    }
}

fn is_request(line: &str) -> bool {
    serde_json::from_str::<Value>(line)
        .is_ok_and(|m| m.get("id").is_some() && m.get("method").is_some_and(Value::is_string))
}

/// A wait that ended with nothing taken: the one answer a cancelled request can do without.
fn took_nothing(reply: &Value) -> bool {
    reply.pointer("/result/structuredContent/timeout") == Some(&Value::Bool(true))
}

fn read_lines<R: BufRead>(input: R, pending: &Pending, lines: &SyncSender<io::Result<String>>) {
    for line in input.lines() {
        let done = line.is_err();
        if let Ok(line) = &line
            && !pending.note(line)
        {
            continue;
        }
        if lines.send(line).is_err() || done {
            return;
        }
    }
}

impl<B: Backend + ?Sized> McpServer<'_, B> {
    /// [`McpServer::serve`] for a client that can cancel: a cancelled `klatch_wait` ends and is not answered, and a
    /// request cancelled before it starts is not run. A request that already took effect is answered.
    pub fn serve_cancellable<R, W>(&self, input: R, output: W) -> io::Result<()>
    where
        R: BufRead + Send + 'static,
        W: Write,
    {
        let pending = Arc::new(Pending::default());
        let (send, lines) = sync_channel(READ_AHEAD);
        let reader = Arc::clone(&pending);
        // not joined: it may be blocked on input that never ends, and it dies with the process
        std::thread::spawn(move || read_lines(input, &reader, &send));
        let cancelled = || pending.current_cancelled();
        let server = McpServer {
            session: self.session,
            instructions: self.instructions.clone(),
            channel: self.channel,
            cancel: Some(&cancelled),
        };
        server.serve_queued(&lines, &pending, output)
    }

    fn serve_queued<W: Write>(
        &self,
        lines: &Receiver<io::Result<String>>,
        pending: &Pending,
        mut output: W,
    ) -> io::Result<()> {
        for line in lines {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let request = is_request(&line);
            let skip = request && pending.current_cancelled();
            let reply = (!skip).then(|| self.handle_line(&line)).flatten();
            let abandoned = request && pending.current_cancelled();
            if request {
                pending.with(|p| (!p.is_empty()).then(|| p.remove(0)));
            }
            if let Some(reply) = reply.filter(|r| !(abandoned && took_nothing(r))) {
                writeln!(output, "{reply}")?;
                output.flush()?;
            }
        }
        Ok(())
    }
}

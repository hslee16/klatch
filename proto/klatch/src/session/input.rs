//! A session's input: a helper thread reads lines into a queue with a byte budget, and the session loop takes them in
//! batches.
//!
//! The budget is the backpressure (#2396). A session that is busy (blocked on its output, or waiting on the store)
//! stops taking from the queue; once the budget is spent the thread waits and stops reading, and the peer is held back
//! by whatever is behind the input: the socket, the pipe, or the HTTP and WebSocket transports' inbox (where
//! `POST /v1/frames` answers 429). The allowance is generous so that a client which writes a batch before it reads
//! anything still works; lines are queued undecoded, since a decoded frame can take many times the memory of its line.
//! It cannot hang a guarded session: a peer that does not read its output is ended after `SessionConfig::stall`, the
//! session drops its queue, and that releases the waiting thread.

use super::Item;
use crate::protocol::FrameReader;
use crate::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use crate::sync::{Condvar, Mutex, MutexGuard, thread};
use std::io::BufRead;
use std::sync::Arc;
use std::time::Duration;

/// What the lines a session holds may cost, queued and in the batch being answered together. One line more than this is
/// held in the reader's hand, and a line that alone costs more is let through when nothing else is held.
pub(crate) const INPUT_BUDGET: usize = 16 * 1024 * 1024;

/// What a line costs beside its own bytes, so that a flood of tiny lines is bounded too.
const LINE_OVERHEAD: usize = 128;

/// What one item counts against the budget.
pub(crate) fn cost(item: &Item) -> usize {
    LINE_OVERHEAD + item.as_ref().map_or(0, String::len)
}

#[derive(Default)]
struct Held {
    /// The cost of every item queued or in the last batch.
    all: usize,
    /// The cost of the last batch, given back when the session asks for the next one.
    batch: usize,
    /// The session has stopped listening.
    closed: bool,
}

struct Budget {
    limit: usize,
    held: Mutex<Held>,
    freed: Condvar,
}

impl Budget {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait until there is room for `cost`; false when the session has stopped listening.
    fn take(&self, cost: usize) -> bool {
        let mut held = self.held();
        while !held.closed && held.all > 0 && held.all.saturating_add(cost) > self.limit {
            held = self.freed.wait(held).unwrap_or_else(|e| e.into_inner());
        }
        held.all += cost;
        !held.closed
    }
}

/// The session's end of the input. Dropping it releases a reader that is waiting for room.
pub(crate) struct Input {
    rx: Receiver<Item>,
    budget: Arc<Budget>,
}

impl Drop for Input {
    fn drop(&mut self) {
        self.budget.held().closed = true;
        self.budget.freed.notify_all();
    }
}

impl Input {
    /// The batch the session had is answered: its room is free.
    fn give_back(&self) {
        let mut held = self.budget.held();
        held.all -= held.batch;
        held.batch = 0;
        self.budget.freed.notify_all();
    }

    fn taken(&self, item: &Item) {
        self.budget.held().batch += cost(item);
    }
}

fn read_into<R: BufRead>(input: R, tx: &Sender<Item>, budget: &Budget) {
    let mut reader = FrameReader::new(input);
    while let Some(item) = reader.next_raw() {
        if !budget.take(cost(&item)) || tx.send(item).is_err() {
            break;
        }
    }
}

/// Read the input on a helper thread, so the session can handle requests and poll the store meanwhile.
pub(crate) fn read_in_background<R: BufRead + Send + 'static>(input: R) -> Input {
    spawn_reader(input).0
}

/// The same, with the handle of the reader thread, for a session that can stop the input and join the thread (#146).
/// Drop the `Input` before joining: that is what releases a thread waiting for room.
pub(crate) fn spawn_reader<R: BufRead + Send + 'static>(
    input: R,
) -> (Input, thread::JoinHandle<()>) {
    spawn_within(input, INPUT_BUDGET)
}

/// `spawn_reader` with another budget.
pub(crate) fn spawn_within<R: BufRead + Send + 'static>(
    input: R,
    limit: usize,
) -> (Input, thread::JoinHandle<()>) {
    let (tx, rx) = channel();
    let budget = Arc::new(Budget {
        limit,
        held: Mutex::new(Held::default()),
        freed: Condvar::new(),
    });
    let theirs = budget.clone();
    let handle = thread::spawn(move || read_into(input, &tx, &theirs));
    (Input { rx, budget }, handle)
}

/// What arrived within `wait`, and (in `open`) whether the input is still open. The caller has finished with the batch
/// of its last call. A batch cannot outgrow the budget, which is given back only on the next call.
pub(crate) fn collect(input: &Input, wait: Duration, open: &mut bool) -> Vec<Item> {
    input.give_back();
    let mut items = Vec::new();
    match crate::sync::recv_within(&input.rx, wait) {
        Ok(item) => items.push(item),
        Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => *open = false,
    }
    while *open {
        match input.rx.try_recv() {
            Ok(item) => items.push(item),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => *open = false,
        }
    }
    items.iter().for_each(|item| input.taken(item));
    items
}

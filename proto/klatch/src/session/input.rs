//! A session's input: a helper thread reads lines into a bounded queue that the session loop takes in batches.
//!
//! The bound is the backpressure (#2396). A session that is busy (blocked on its output, or waiting on the store) stops
//! taking from the queue, the thread then waits in `send` and stops reading, and the peer is held back by whatever is
//! behind the input: the socket, the pipe, or the HTTP and WebSocket transports' inbox (where `POST /v1/frames` answers
//! 429). It cannot deadlock a guarded session: a peer that also stops reading its output is ended after
//! `SessionConfig::stall`, the session drops its end of the queue, and the waiting `send` fails.

use super::Item;
use crate::protocol::FrameReader;
use crate::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, sync_channel};
use crate::sync::thread;
use std::io::BufRead;
use std::time::Duration;

/// The most lines waiting for the session loop, and the most it takes in one batch. A session therefore holds at most
/// two of these, and one line in the reader's hand, each at most `MAX_LINE_BYTES`. They are queued undecoded, so only
/// the frame being answered is held as JSON.
pub(crate) const INPUT_QUEUE: usize = 16;

/// Read the input on a helper thread, so the session can handle requests and poll the store meanwhile.
pub(crate) fn read_in_background<R: BufRead + Send + 'static>(input: R) -> Receiver<Item> {
    spawn_reader(input).0
}

/// The same, with the handle of the reader thread, for a session that can stop the input and join the thread (#146).
/// Drop the receiver before joining: that is what releases a thread waiting on a full queue.
pub(crate) fn spawn_reader<R: BufRead + Send + 'static>(
    input: R,
) -> (Receiver<Item>, thread::JoinHandle<()>) {
    let (tx, rx) = sync_channel(INPUT_QUEUE);
    let handle = thread::spawn(move || {
        let mut reader = FrameReader::new(input);
        while let Some(item) = reader.next_raw() {
            if tx.send(item).is_err() {
                break;
            }
        }
    });
    (rx, handle)
}

/// What arrived within `wait`, at most [`INPUT_QUEUE`] items (a reader that refills the queue as it is drained must not
/// keep the batch growing), and (in `open`) whether the input is still open.
pub(crate) fn collect(rx: &Receiver<Item>, wait: Duration, open: &mut bool) -> Vec<Item> {
    let mut items = Vec::new();
    match crate::sync::recv_within(rx, wait) {
        Ok(item) => items.push(item),
        Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => *open = false,
    }
    while *open && items.len() < INPUT_QUEUE {
        match rx.try_recv() {
            Ok(item) => items.push(item),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => *open = false,
        }
    }
    items
}

//! The session's input is bounded (#2396): while the session is not answering, the reader thread stops reading instead
//! of queuing parsed frames without limit, so the transport behind it (TCP, a pipe, the 16-slot inbox) holds back the
//! peer.

use super::live::fast;
use super::*;
use crate::session::{Closer, INPUT_QUEUE, collect, spawn_reader};
use std::io::{self, BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// An input that hands out one request line per read and counts them, up to `total`.
struct Flood {
    taken: Arc<AtomicUsize>,
    total: usize,
    line: Vec<u8>,
    at: usize,
}

impl Read for Flood {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.at == self.line.len() {
            if self.taken.load(Ordering::SeqCst) == self.total {
                return Ok(0);
            }
            let n = self.taken.fetch_add(1, Ordering::SeqCst);
            self.line =
                format!("{}\n", req(&n.to_string(), "no_such_method", json!({}))).into_bytes();
            self.at = 0;
        }
        let n = out.len().min(self.line.len() - self.at);
        out[..n].copy_from_slice(&self.line[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// An output whose writes block until the session's closer opens the gate, as a peer that never reads.
struct NeverRead(Arc<(Mutex<bool>, Condvar)>);

impl Write for NeverRead {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let mut open = self.0.0.lock().unwrap();
        while !*open {
            open = self.0.1.wait(open).unwrap();
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_session_blocked_on_output_stops_reading_its_input() {
    const TOTAL: usize = 5_000;
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let taken = Arc::new(AtomicUsize::new(0));
    let input = BufReader::with_capacity(
        1,
        Flood {
            taken: taken.clone(),
            total: TOTAL,
            line: Vec::new(),
            at: 0,
        },
    );
    let theirs = gate.clone();
    let closer: Closer = Box::new(move || {
        *theirs.0.lock().unwrap() = true;
        theirs.1.notify_all();
    });
    let mut config = fast();
    config.outgoing = 4;
    config.stall = Duration::from_millis(1_000);
    let (g, who) = (gateway(), alice());
    let ended = Session::new(&g, &who, &config).serve_guarded(input, NeverRead(gate), Some(closer));
    assert_eq!(
        ended
            .expect_err("a stopped consumer ends the session")
            .kind(),
        io::ErrorKind::TimedOut
    );
    // what the reader may have taken: the batch being answered, a full queue behind it, the line in the reader's hand,
    // and the few requests answered into the output queue before it filled
    let bound = 2 * INPUT_QUEUE + config.outgoing + 8;
    let taken = taken.load(Ordering::SeqCst);
    assert!(
        taken <= bound,
        "the session read {taken} of {TOTAL} requests while it could answer none (bound {bound})"
    );
}

#[test]
fn one_look_at_the_input_takes_no_more_than_a_queue_of_items() {
    // a reader that refills the queue as fast as it is drained must not keep `collect` collecting for ever
    let (tx, rx) = channel();
    for n in 0..3 * INPUT_QUEUE {
        tx.send(Ok(n.to_string())).unwrap();
    }
    let mut open = true;
    let items = collect(&rx, Duration::from_millis(1), &mut open);
    assert_eq!(items.len(), INPUT_QUEUE);
    assert!(open);
}

#[test]
fn what_waits_in_the_queue_is_the_line_as_it_came_not_the_decoded_frame() {
    // a decoded frame can take many times the memory of its line, so it is decoded only when the session gets to it
    let line = req("1", "no_such_method", json!({"a": [[0], [0]]})).to_string();
    let (rx, reader) = spawn_reader(std::io::Cursor::new(format!("\n{line}\n").into_bytes()));
    assert_eq!(rx.recv().unwrap(), Ok(line));
    assert!(rx.recv().is_err(), "a blank line is not queued");
    reader.join().unwrap();
}

#[test]
fn every_request_of_an_input_longer_than_the_queue_is_answered_in_order() {
    let lines: Vec<Value> = (0..5 * INPUT_QUEUE + 3)
        .map(|n| req(&n.to_string(), "no_such_method", json!({})))
        .collect();
    let ids: Vec<String> = run(&gateway(), &alice(), &lines)
        .into_iter()
        .filter_map(|f| match f {
            ServerFrame::Response { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    let sent: Vec<String> = (0..lines.len()).map(|n| n.to_string()).collect();
    assert_eq!(ids, sent);
}

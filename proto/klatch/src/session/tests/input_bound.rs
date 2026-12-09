//! The session's input is bounded (#2396): while the session is not answering, the reader thread stops reading instead
//! of queuing input without limit, so the transport behind it (TCP, a pipe, the 16-slot inbox) holds back the
//! peer.

use super::live::fast;
use super::*;
use crate::session::{Closer, INPUT_BUDGET, collect, cost, spawn_reader, spawn_within};
use std::io::{self, BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// The padding of a flooded request, so that the budget is a number of lines that is quick to pass.
const PAD: usize = 64 * 1024;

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
            let pad = json!({ "pad": "x".repeat(PAD) });
            self.line = format!("{}\n", req(&n.to_string(), "no_such_method", pad)).into_bytes();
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
    const TOTAL: usize = 600;
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let taken = Arc::new(AtomicUsize::new(0));
    let input = BufReader::new(Flood {
        taken: taken.clone(),
        total: TOTAL,
        line: Vec::new(),
        at: 0,
    });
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
    // what the reader may have taken: the budget (queued and in the batch being answered), the line in its hand, and
    // the few requests answered into the output queue before it filled
    let bound = INPUT_BUDGET / PAD + config.outgoing + 8;
    let taken = taken.load(Ordering::SeqCst);
    assert!(
        taken <= bound,
        "the session read {taken} of {TOTAL} requests while it could answer none (bound {bound})"
    );
}

#[test]
fn a_batch_never_holds_more_than_the_budget_and_a_line_over_it_still_arrives() {
    let lines: Vec<String> = (0..50)
        .map(|n| format!("{n:02}{}", "x".repeat(if n == 25 { 5_000 } else { 100 })))
        .collect();
    let input = std::io::Cursor::new(lines.join("\n").into_bytes());
    let limit = 1_000;
    let (rx, reader) = spawn_within(input, limit);
    let (mut got, mut open) = (Vec::new(), true);
    while open {
        let batch = collect(&rx, Duration::from_millis(1), &mut open);
        let held: usize = batch.iter().map(cost).sum();
        assert!(
            held <= limit || batch.len() == 1,
            "{} lines cost {held}",
            batch.len()
        );
        got.extend(batch.into_iter().map(|line| line.expect("a line")));
    }
    assert_eq!(got, lines);
    reader.join().unwrap();
}

#[test]
fn what_waits_in_the_queue_is_the_line_as_it_came_not_the_decoded_frame() {
    // a decoded frame can take many times the memory of its line, so it is decoded only when the session gets to it
    let line = req("1", "no_such_method", json!({"a": [[0], [0]]})).to_string();
    let (rx, reader) = spawn_reader(std::io::Cursor::new(format!("\n{line}\n").into_bytes()));
    let (mut got, mut open) = (Vec::new(), true);
    while open {
        got.extend(collect(&rx, Duration::from_millis(1), &mut open));
    }
    assert_eq!(got, vec![Ok(line)], "a blank line is not queued");
    reader.join().unwrap();
}

#[test]
fn every_request_of_an_input_larger_than_the_budget_is_answered_in_order() {
    let pad = "x".repeat(900_000);
    let lines: Vec<Value> = (0..2 * INPUT_BUDGET / pad.len() + 3)
        .map(|n| req(&n.to_string(), "no_such_method", json!({ "pad": pad })))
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

/// The owner raised the per-session input cap to 16 MiB (#2603); PROTOCOL.md names the same figure.
#[test]
fn the_input_budget_is_sixteen_mebibytes() {
    assert_eq!(INPUT_BUDGET, 16 * 1024 * 1024);
}

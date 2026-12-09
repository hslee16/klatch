//! #2587: a look at the binding that answers `Busy` says nothing about it, so a session runs no request and delivers no
//! message until a look succeeds.

use super::*;
use std::cell::{Cell, RefCell};
use std::io::{BufReader, Write};
use std::time::Duration;

fn gone() -> Error {
    Error::Refused {
        rule: "ssh-key-unmapped".into(),
        reason: "the key is no longer mapped".into(),
    }
}

fn busy() -> Error {
    Error::Busy("locked".into())
}

fn quick() -> SessionConfig {
    SessionConfig {
        poll: Duration::from_millis(5),
        ..Default::default()
    }
}

fn decode(out: &[u8]) -> Vec<ServerFrame> {
    String::from_utf8(out.to_vec())
        .unwrap()
        .lines()
        .map(|l| decode_server_line(l).unwrap())
        .collect()
}

fn bodies(g: &Gateway<SqliteStore>) -> Vec<String> {
    g.join(&bob(), "r").unwrap();
    let read = g.read(&bob(), "r", true).unwrap();
    read.into_iter().map(|m| m.body).collect()
}

/// Run a session whose one post is already queued before the first look (#2583), looking with `check`.
fn post_under(g: &Gateway<SqliteStore>, check: &dyn Fn() -> Result<()>) -> Vec<ServerFrame> {
    let who = alice();
    let config = quick();
    let line = format!("{}\n", req("p", "post", json!({"room":"r","body":"held"})));
    let (rx, reader) = crate::session::input::spawn_reader(Cursor::new(line));
    reader.join().unwrap();
    let mut out = Vec::new();
    Session::new(g, &who, &config)
        .fixed_member()
        .rechecked(check)
        .run(&rx, &mut crate::session::Out::new(&mut out))
        .unwrap();
    decode(&out)
}

#[test]
fn a_batch_read_while_the_look_is_busy_is_refused_when_the_binding_turns_out_to_be_gone() {
    let g = gateway();
    let looks = Cell::new(0);
    let check = || {
        looks.set(looks.get() + 1);
        Err(if looks.get() <= 3 { busy() } else { gone() })
    };
    let frames = post_under(&g, &check);
    assert!(!response(&frames, "p").0, "{frames:?}");
    assert!(frames.iter().any(|f| matches!(
        f,
        ServerFrame::Refusal { request: Some(i), rule, .. } if i == "p" && rule == "ssh-key-unmapped"
    )));
    assert!(bodies(&g).is_empty());
}

#[test]
fn a_batch_read_while_the_look_is_busy_runs_after_a_look_succeeds() {
    let g = gateway();
    let looks = Cell::new(0);
    let check = || {
        looks.set(looks.get() + 1);
        if looks.get() <= 3 {
            // nothing of the batch has run yet
            assert!(g.head(&alice(), "r").map_or(true, |h| h == 0));
            return Err(busy());
        }
        Ok(())
    };
    let frames = post_under(&g, &check);
    assert!(response(&frames, "p").0, "{frames:?}");
    assert!(looks.get() >= 4, "{}", looks.get());
    assert_eq!(bodies(&g), ["held"]);
}

/// An output the check can look at while the session writes to it.
struct Seen<'a>(&'a RefCell<Vec<u8>>);

impl Write for Seen<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_subscription_is_sent_nothing_while_the_look_is_busy() {
    let g = gateway();
    g.join(&bob(), "r").unwrap();
    let who = alice();
    let config = quick();
    let written = RefCell::new(Vec::new());
    let busy_looks = Cell::new(0);
    let check = || {
        if !String::from_utf8_lossy(&written.borrow()).contains("caught_up") {
            return Ok(());
        }
        if busy_looks.get() == 0 {
            g.post(&bob(), "r", "after the unmap").unwrap();
        }
        busy_looks.set(busy_looks.get() + 1);
        Err(if busy_looks.get() <= 3 {
            busy()
        } else {
            gone()
        })
    };
    let (reader, mut writer) = std::io::pipe().unwrap();
    let subscribe = req("s", "subscribe", json!({"room":"r","from_seq":0}));
    writeln!(writer, "{subscribe}").unwrap();
    Session::new(&g, &who, &config)
        .rechecked(&check)
        .serve(BufReader::new(reader), Seen(&written))
        .unwrap();
    let frames = decode(&written.borrow());
    assert!(response(&frames, "s").0, "{frames:?}");
    assert!(
        !frames
            .iter()
            .any(|f| matches!(f, ServerFrame::Message { .. })),
        "{frames:?}"
    );
}

/// An output whose consumer goes away after the first frame it takes.
struct GoneAfterOne(bool);

impl Write for GoneAfterOne {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.0 {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        self.0 = buf.ends_with(b"\n");
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_session_held_by_a_busy_look_ends_when_its_consumer_goes_and_runs_nothing() {
    let g = gateway();
    let who = alice();
    let config = SessionConfig {
        heartbeat: Duration::from_millis(5),
        ..quick()
    };
    // bounded, so a session that does not end on the broken output fails here instead of hanging
    let looks = Cell::new(0);
    let check = || {
        looks.set(looks.get() + 1);
        Err(if looks.get() <= 2_000 { busy() } else { gone() })
    };
    let line = format!("{}\n", req("p", "post", json!({"room":"r","body":"held"})));
    let (rx, reader) = crate::session::input::spawn_reader(Cursor::new(line));
    reader.join().unwrap();
    let mut out = crate::session::Out::new(GoneAfterOne(false));
    let ended = Session::new(&g, &who, &config)
        .rechecked(&check)
        .run(&rx, &mut out);
    assert_eq!(ended.unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    assert!(bodies(&g).is_empty());
}

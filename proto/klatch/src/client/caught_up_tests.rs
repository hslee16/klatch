//! #2413: `collect(true, ..)` waits for every subscribed room. The whole session is in the reader before the first
//! call, so nothing here depends on timing: a `collect` that waits for a mark that is not there meets the end of the
//! input and is an error.

use super::*;

const WAIT: Duration = Duration::from_secs(5);

fn ok(n: u32) -> String {
    format!(r#"{{"v":1,"type":"response","id":"c{n}","ok":true,"result":{{"head":0}}}}"#)
}

fn refused(n: u32) -> String {
    format!(
        r#"{{"v":1,"type":"response","id":"c{n}","ok":false,"error":{{"code":"not_found","message":"m"}}}}"#
    )
}

fn caught(room: &str, seq: u64) -> String {
    format!(r#"{{"v":1,"type":"caught_up","room":"{room}","seq":{seq}}}"#)
}

fn said(room: &str, seq: u64) -> String {
    format!(
        r#"{{"v":1,"type":"message","room":"{room}","seq":{seq},"id":"i","sender":"s","attribution":"unattributed","label":"public","body":"x","ts":0}}"#
    )
}

fn scripted(lines: &[String]) -> Client {
    let hello =
        r#"{"v":1,"type":"hello","member":"m","attribution":"unattributed","clearance":"public"}"#;
    let input = format!("{hello}\n{}\n", lines.join("\n"));
    Client::over(
        std::io::Cursor::new(input.into_bytes()),
        std::io::sink(),
        Box::new(|| {}),
        &Identity::none(),
    )
    .unwrap()
}

fn seqs(got: &Collected) -> Vec<u64> {
    got.messages.iter().map(|m| m.seq).collect()
}

#[test]
fn a_room_subscribed_after_another_caught_up_is_waited_for() {
    let mut c = scripted(&[ok(1), caught("a", 7), ok(2), said("b", 1), caught("b", 1)]);
    c.subscribe("a", 0).unwrap();
    assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(7));
    c.subscribe("b", 0).unwrap();
    let got = c.collect(true, WAIT).unwrap();
    assert_eq!((seqs(&got), got.caught_up), (vec![1], Some(1)));
}

#[test]
fn every_subscribed_room_is_waited_for() {
    let mut c = scripted(&[ok(1), ok(2), caught("a", 7), said("b", 1), caught("b", 1)]);
    c.subscribe("a", 0).unwrap();
    c.subscribe("b", 0).unwrap();
    let got = c.collect(true, WAIT).unwrap();
    assert_eq!((seqs(&got), got.caught_up), (vec![1], Some(1)));
}

#[test]
fn caught_up_is_none_while_a_subscribed_room_is_still_replaying() {
    let mut c = scripted(&[ok(1), ok(2), caught("a", 7)]);
    c.subscribe("a", 0).unwrap();
    c.subscribe("b", 0).unwrap();
    assert!(
        c.next_message(WAIT).is_err(),
        "the input is read to its end"
    );
    assert_eq!(c.collect(false, WAIT).unwrap().caught_up, None);
}

#[test]
fn a_mark_of_the_replaced_stream_does_not_end_the_wait_after_a_resubscribe() {
    let mut c = scripted(&[ok(1), caught("r", 1), ok(2), said("r", 2), caught("r", 2)]);
    c.subscribe("r", 0).unwrap();
    c.subscribe("r", 0).unwrap();
    let got = c.collect(true, WAIT).unwrap();
    assert_eq!((seqs(&got), got.caught_up), (vec![2], Some(2)));
}

#[test]
fn a_room_that_was_unsubscribed_is_not_waited_for() {
    let mut c = scripted(&[ok(1), ok(2), ok(3), caught("b", 3)]);
    c.subscribe("a", 0).unwrap();
    c.unsubscribe("a").unwrap();
    c.subscribe("b", 0).unwrap();
    assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(3));
}

#[test]
fn a_refused_subscribe_leaves_nothing_to_wait_for() {
    let mut c = scripted(&[ok(1), caught("a", 7), refused(2)]);
    c.subscribe("a", 0).unwrap();
    c.collect(true, WAIT).unwrap();
    assert!(c.subscribe("no", 0).is_err());
    assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(7));
}

fn dropped(room: &str) -> String {
    format!(
        r#"{{"v":1,"type":"refusal","room":"{room}","rule":"stream.backend","reason":"store failed"}}"#
    )
}

#[test]
fn a_room_whose_stream_was_refused_before_caught_up_is_not_waited_for_and_is_reported() {
    let mut c = scripted(&[ok(1), ok(2), caught("a", 7), dropped("b")]);
    c.subscribe("a", 0).unwrap();
    c.subscribe("b", 0).unwrap();
    let started = Instant::now();
    let got = c.collect(true, WAIT).unwrap();
    assert!(started.elapsed() < WAIT, "the wait ended with the refusal");
    assert_eq!(got.caught_up, None, "a room never caught up");
    assert_eq!(c.ended_rooms(), vec!["b".to_string()]);
}

/// A reader fed line by line from the test, so a frame arrives exactly when the test says (#2459).
struct Fed(std::sync::mpsc::Receiver<Vec<u8>>, Vec<u8>);

impl Read for Fed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv() {
                Ok(bytes) => self.1 = bytes,
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.1.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

#[test]
fn last_frame_age_grows_while_silent_and_resets_on_a_heartbeat() {
    let (tx, rx) = std::sync::mpsc::channel();
    let hello =
        r#"{"v":1,"type":"hello","member":"m","attribution":"unattributed","clearance":"public"}"#;
    tx.send(format!("{hello}\n").into_bytes()).unwrap();
    let mut c = Client::over(
        Fed(rx, Vec::new()),
        std::io::sink(),
        Box::new(|| {}),
        &Identity::none(),
    )
    .unwrap();
    assert!(c.last_frame_age() < WAIT);
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        c.last_frame_age() >= Duration::from_millis(600),
        "nothing arrived, so the age grew"
    );
    tx.send(b"{\"v\":1,\"type\":\"heartbeat\",\"ts\":0}\n".to_vec())
        .unwrap();
    assert!(
        c.next_message(Duration::from_millis(100))
            .unwrap()
            .is_none()
    );
    assert!(
        c.last_frame_age() < Duration::from_millis(500),
        "a frame arrived, so the age restarted"
    );
}

#[test]
fn a_refusal_without_a_room_ends_no_wait() {
    let refusal = r#"{"v":1,"type":"refusal","rule":"stream.backend","reason":"x"}"#;
    let mut c = scripted(&[ok(1), refusal.to_string(), caught("a", 7)]);
    c.subscribe("a", 0).unwrap();
    assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(7));
    assert!(c.ended_rooms().is_empty());
}

#[test]
fn subscribing_or_unsubscribing_a_room_clears_its_ended_mark() {
    let mut c = scripted(&[
        ok(1),
        dropped("b"),
        ok(2),
        caught("b", 4),
        ok(3),
        dropped("c"),
        ok(4),
    ]);
    c.subscribe("b", 0).unwrap();
    c.collect(true, WAIT).unwrap();
    assert_eq!(c.ended_rooms(), vec!["b".to_string()]);
    c.subscribe("b", 0).unwrap();
    assert!(c.ended_rooms().is_empty());
    assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(4));
    c.subscribe("c", 0).unwrap();
    c.collect(true, WAIT).unwrap();
    assert_eq!(c.ended_rooms(), vec!["c".to_string()]);
    c.unsubscribe("c").unwrap();
    assert!(c.ended_rooms().is_empty());
}

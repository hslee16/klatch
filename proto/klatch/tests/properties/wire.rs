//! The wire codec (#3238): a valid frame survives encode then decode unchanged, and a frame cut at any byte is refused.

use hegel::TestCase;
use hegel::generators as gs;
use klatch::protocol::{
    Attribution, ClientFrame, ErrorBody, FrameReader, ServerFrame, WireRef, decode_client_line,
    decode_server_line, encode_line,
};
use serde_json::{Value, json};

fn text(tc: &TestCase) -> String {
    tc.draw(gs::text())
}

fn maybe_text(tc: &TestCase) -> Option<String> {
    tc.draw(gs::booleans()).then(|| text(tc))
}

fn number(tc: &TestCase) -> u64 {
    tc.draw(gs::integers::<u64>())
}

/// A JSON value nested at most `depth` deep.
fn value(tc: &TestCase, depth: u8) -> Value {
    let kinds = if depth == 0 { 3 } else { 5 };
    match tc.draw(gs::integers::<u8>().max_value(kinds)) {
        0 => Value::Null,
        1 => json!(tc.draw(gs::booleans())),
        2 => json!(tc.draw(gs::integers::<i64>())),
        3 => json!(text(tc)),
        4 => Value::Array((0..small(tc)).map(|_| value(tc, depth - 1)).collect()),
        _ => Value::Object(
            (0..small(tc))
                .map(|_| (text(tc), value(tc, depth - 1)))
                .collect(),
        ),
    }
}

fn small(tc: &TestCase) -> u8 {
    tc.draw(gs::integers::<u8>().max_value(2))
}

fn attribution(tc: &TestCase) -> Attribution {
    if tc.draw(gs::booleans()) {
        Attribution::Verified
    } else {
        Attribution::Unattributed
    }
}

fn wire_ref(tc: &TestCase) -> WireRef {
    WireRef {
        kind: text(tc),
        value: text(tc),
        label: maybe_text(tc),
        snippet: maybe_text(tc),
    }
}

fn message(tc: &TestCase) -> ServerFrame {
    ServerFrame::Message {
        v: 1,
        room: text(tc),
        // a message seq starts at 1
        seq: number(tc).max(1),
        id: text(tc),
        sender: text(tc),
        attribution: attribution(tc),
        label: text(tc),
        body: text(tc),
        ts: tc.draw(gs::integers::<i64>()),
        kind: maybe_text(tc),
        payload: maybe_text(tc),
        advisory: tc.draw(gs::booleans()),
        directive: tc.draw(gs::booleans()),
        scope: maybe_text(tc),
        refs: (0..small(tc)).map(|_| wire_ref(tc)).collect(),
    }
}

fn response(tc: &TestCase) -> ServerFrame {
    let ok = tc.draw(gs::booleans());
    // a success carries no error, a failure must; `result: null` is the same as no result on the wire
    let result = Some(value(tc, 2)).filter(|r| tc.draw(gs::booleans()) && !r.is_null());
    let error = (!ok).then(|| ErrorBody {
        code: text(tc),
        message: text(tc),
    });
    ServerFrame::Response {
        v: 1,
        id: text(tc),
        ok,
        result,
        error,
    }
}

fn server_frame(tc: &TestCase) -> ServerFrame {
    match tc.draw(gs::integers::<u8>().max_value(5)) {
        0 => message(tc),
        1 => response(tc),
        2 => ServerFrame::Hello {
            v: 1,
            member: text(tc),
            attribution: attribution(tc),
            clearance: text(tc),
        },
        3 => ServerFrame::CaughtUp {
            v: 1,
            room: text(tc),
            seq: number(tc),
        },
        4 => ServerFrame::Heartbeat {
            v: 1,
            ts: tc.draw(gs::integers::<i64>()),
        },
        _ => ServerFrame::Refusal {
            v: 1,
            request: maybe_text(tc),
            room: maybe_text(tc),
            rule: text(tc),
            reason: text(tc),
        },
    }
}

fn client_frame(tc: &TestCase) -> ClientFrame {
    if tc.draw(gs::booleans()) {
        ClientFrame::Request {
            v: 1,
            id: text(tc),
            method: text(tc),
            params: value(tc, 2),
        }
    } else {
        ClientFrame::Ack {
            v: 1,
            room: text(tc),
            seq: number(tc),
        }
    }
}

/// The line is one line, and no strict prefix of its JSON, cut at any byte (inside a character too), decodes: not as a
/// string, and not through the reader of a stream that ended there, after one whole frame.
fn assert_every_cut_is_refused<T: std::fmt::Debug>(
    line: &str,
    decode: impl Fn(&str) -> bool,
    next: impl Fn(&mut FrameReader<&[u8]>) -> Option<Result<T, klatch::protocol::DecodeError>>,
) {
    let body = line.strip_suffix('\n').expect("newline terminated");
    assert!(!body.contains('\n'), "a frame spans lines: {line:?}");
    for cut in 0..body.len() {
        if body.is_char_boundary(cut) {
            assert!(!decode(&body[..cut]), "accepted the cut {:?}", &body[..cut]);
        }
        let stream = [line.as_bytes(), &body.as_bytes()[..cut]].concat();
        let mut reader = FrameReader::new(stream.as_slice());
        assert!(matches!(next(&mut reader), Some(Ok(_))), "whole frame lost");
        while let Some(item) = next(&mut reader) {
            assert!(item.is_err(), "cut at byte {cut} of {line:?} gave {item:?}");
        }
    }
}

#[hegel::test]
fn a_server_frame_survives_the_wire_unchanged(tc: TestCase) {
    let frame = server_frame(&tc);
    let line = encode_line(&frame);
    assert_eq!(decode_server_line(&line), Ok(frame.clone()), "{line:?}");
    let two = line.repeat(2);
    let mut reader = FrameReader::new(two.as_bytes());
    assert_eq!(reader.next_server(), Some(Ok(frame.clone())));
    assert_eq!(reader.next_server(), Some(Ok(frame)));
    assert_eq!(reader.next_server(), None);
}

#[hegel::test]
fn a_client_frame_survives_the_wire_unchanged(tc: TestCase) {
    let frame = client_frame(&tc);
    let line = encode_line(&frame);
    assert_eq!(decode_client_line(&line), Ok(frame.clone()), "{line:?}");
    let mut reader = FrameReader::new(line.as_bytes());
    assert_eq!(reader.next_client(), Some(Ok(frame)));
    assert_eq!(reader.next_client(), None);
}

#[hegel::test]
fn a_frame_cut_at_any_byte_is_refused(tc: TestCase) {
    let server = encode_line(&server_frame(&tc));
    assert_every_cut_is_refused(
        &server,
        |s| decode_server_line(s).is_ok(),
        |r| r.next_server(),
    );
    let client = encode_line(&client_frame(&tc));
    assert_every_cut_is_refused(
        &client,
        |s| decode_client_line(s).is_ok(),
        |r| r.next_client(),
    );
}

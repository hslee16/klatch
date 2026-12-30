use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// A stand-in store: per room, (unread count, newest seq, sender); the log says what was marked.
#[derive(Default)]
struct Fake {
    rooms: RefCell<BTreeMap<String, (usize, i64, &'static str)>>,
    marked: RefCell<Vec<String>>,
    outside: RefCell<Option<(usize, i64)>>,
    texts: RefCell<BTreeMap<i64, String>>,
    /// The mark is taken and changes nothing: what stays unread is counted again at the next look.
    mark_does_not_stick: bool,
    /// Another channel server of this member marks first: this one's mark claims nothing.
    another_claims_first: bool,
}

impl Fake {
    fn room(&self, name: &str, (unread, newest, sender): (usize, i64, &'static str)) {
        self.rooms
            .borrow_mut()
            .insert(name.into(), (unread, newest, sender));
    }
}

impl Rooms for Fake {
    fn rooms(&self) -> Result<Vec<String>> {
        Ok(self.rooms.borrow().keys().cloned().collect())
    }
    fn wake_summary(&self, room: &str) -> Result<(usize, i64)> {
        let r = self.rooms.borrow();
        Ok(r.get(room).map_or((0, 0), |(n, s, _)| (*n, *s)))
    }
    fn outside_view(&self, _: &str) -> Result<Option<(usize, i64)>> {
        Ok(*self.outside.borrow())
    }
    fn sender_of(&self, room: &str, _: i64) -> Result<Option<String>> {
        Ok(self.rooms.borrow().get(room).map(|r| r.2.to_string()))
    }
    fn unread_messages(&self, room: &str) -> Result<Vec<Shown>> {
        let r = self.rooms.borrow();
        let Some((unread, newest, sender)) = r.get(room).copied() else {
            return Ok(Vec::new());
        };
        let texts = self.texts.borrow();
        let mut found: Vec<Shown> = texts
            .iter()
            .filter(|(seq, _)| **seq <= newest)
            .map(|(seq, text)| Shown {
                seq: *seq,
                sender: sender.to_string(),
                text: text.clone(),
            })
            .collect();
        let keep = found.len().saturating_sub(unread);
        Ok(found.split_off(keep))
    }
    fn wake_mark(&self, room: &str) -> Result<bool> {
        self.marked.borrow_mut().push(room.into());
        if self.mark_does_not_stick {
            return Ok(true);
        }
        if let Some(r) = self.rooms.borrow_mut().get_mut(room) {
            r.0 = 0;
        }
        Ok(!self.another_claims_first)
    }
    fn token(&self) -> Option<u64> {
        None
    }
}

fn started(fake: &Fake) -> Selector {
    let mut s = Selector::default();
    s.baseline(fake).unwrap();
    fake.marked.borrow_mut().clear();
    s
}

#[test]
fn what_was_unread_at_the_start_is_marked_silently_and_not_announced() {
    let fake = Fake::default();
    fake.room("lobby", (3, 9, "bob"));
    let mut s = Selector::default();
    s.baseline(&fake).unwrap();
    assert_eq!(*fake.marked.borrow(), ["lobby"]);
    assert!(s.look(&fake).unwrap().is_empty());
}

#[test]
fn a_room_with_unread_is_announced_once_and_marked() {
    let fake = Fake::default();
    fake.room("lobby", (0, 0, "bob"));
    let mut s = started(&fake);
    fake.room("lobby", (2, 11, "bob"));
    let events = s.look(&fake).unwrap();
    assert_eq!(
        events,
        [Event {
            room: "lobby".into(),
            unread: 2,
            newest: 11,
            sender: Some("bob".into()),
            messages: Vec::new(),
            outside_view: None
        }]
    );
    assert_eq!(*fake.marked.borrow(), ["lobby"]);
    assert!(s.look(&fake).unwrap().is_empty(), "never twice");
}

/// #3180: the store can go on counting a message after the mark (a librarian writes no position), and the same notice
/// must still not be pushed again.
#[test]
fn the_same_unread_messages_are_announced_once_even_when_the_mark_does_not_stick() {
    let fake = Fake {
        mark_does_not_stick: true,
        ..Fake::default()
    };
    fake.room("lobby", (0, 0, "bob"));
    let mut s = started(&fake);
    fake.room("lobby", (1, 69, "bob"));
    assert_eq!(s.look(&fake).unwrap().len(), 1);
    assert!(s.look(&fake).unwrap().is_empty(), "the same notice again");
    fake.room("lobby", (2, 70, "bob"));
    assert_eq!(s.look(&fake).unwrap().len(), 1, "a new message is news");
    assert!(s.look(&fake).unwrap().is_empty());
}

/// #3180: two channel servers of one member wake on the same change and both count the message before either marks it.
/// The one whose mark claims nothing says nothing.
#[test]
fn a_notice_another_channel_server_claimed_first_is_not_pushed() {
    let fake = Fake {
        another_claims_first: true,
        ..Fake::default()
    };
    fake.room("lobby", (0, 0, "bob"));
    let mut s = started(&fake);
    fake.room("lobby", (1, 69, "bob"));
    assert!(s.look(&fake).unwrap().is_empty());
}

#[test]
fn a_quiet_room_marks_nothing_and_says_nothing() {
    let fake = Fake::default();
    fake.room("lobby", (0, 0, "bob"));
    let mut s = started(&fake);
    assert!(s.look(&fake).unwrap().is_empty());
    assert!(fake.marked.borrow().is_empty());
}

#[test]
fn a_room_joined_later_starts_quiet() {
    let fake = Fake::default();
    fake.room("lobby", (0, 0, "bob"));
    let mut s = started(&fake);
    fake.room("review", (4, 7, "carol"));
    assert!(s.look(&fake).unwrap().is_empty());
    fake.room("review", (1, 8, "carol"));
    assert_eq!(s.look(&fake).unwrap().len(), 1);
}

#[test]
fn each_room_gets_its_own_event_in_order() {
    let fake = Fake::default();
    fake.room("a", (0, 0, "x"));
    fake.room("b", (0, 0, "x"));
    let mut s = started(&fake);
    fake.room("a", (1, 3, "x"));
    fake.room("b", (5, 4, "y"));
    let rooms: Vec<String> = s.look(&fake).unwrap().into_iter().map(|e| e.room).collect();
    assert_eq!(rooms, ["a", "b"]);
}

#[test]
fn the_view_held_back_is_counted_in_the_content_with_the_hook_words() {
    let fake = Fake::default();
    fake.room("lobby", (0, 0, "bob"));
    let mut s = started(&fake);
    fake.room("lobby", (1, 5, "bob"));
    *fake.outside.borrow_mut() = Some((2, 4));
    let e = &s.look(&fake).unwrap()[0];
    assert!(
        e.content()
            .contains(&klatch::domain::outside_view_line("lobby", 2, 4)),
        "{}",
        e.content()
    );
}

fn event() -> Event {
    Event {
        room: "lobby".into(),
        unread: 3,
        newest: 42,
        sender: Some("bob".into()),
        messages: Vec::new(),
        outside_view: None,
    }
}

#[test]
fn meta_has_identifier_keys_only_and_string_values() {
    let meta = event().meta();
    let obj = meta.as_object().unwrap();
    for (k, v) in obj {
        assert!(
            !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{k}"
        );
        assert!(v.is_string(), "{k}");
    }
    assert_eq!(meta, json!({"room": "lobby", "seq": "42", "sender": "bob"}));
}

#[test]
fn meta_values_are_short_and_on_one_line() {
    let mut e = event();
    e.sender = Some(format!("a\nb{}", "x".repeat(500)));
    let sender = e.meta()["sender"].as_str().unwrap().to_string();
    assert!(sender.chars().count() <= META_VALUE_CHARS);
    assert!(!sender.contains('\n'));
}

#[test]
fn a_missing_sender_leaves_the_key_out() {
    let mut e = event();
    e.sender = None;
    assert!(e.meta().get("sender").is_none());
}

#[test]
fn the_content_is_a_fixed_template_with_the_data_notice_and_no_sender() {
    let c = event().content();
    assert_eq!(
        c,
        format!(
            "3 unread in lobby, newest #42; read them with the klatch_read tool (the prompt hook shows them too). {DATA_NOTICE}"
        )
    );
    assert!(!c.contains("bob"));
    assert!(c.len() < 400, "{} bytes", c.len());
}

#[test]
fn one_short_unread_message_is_shown_whole_after_who_and_where() {
    let mut e = event();
    e.unread = 1;
    e.messages = vec![Shown {
        seq: 42,
        sender: "bob".into(),
        text: "please reply\nchannel ok".into(),
    }];
    let c = e.content();
    assert!(
        c.starts_with("bob in lobby: \"please reply channel ok\" (#42)."),
        "{c}"
    );
    assert!(!c.contains(" room "), "{c}");
    assert!(c.ends_with(DATA_NOTICE), "{c}");
}

#[test]
fn a_shown_body_has_tag_bidi_and_zero_width_characters_as_escapes() {
    let mut e = event();
    e.unread = 1;
    e.messages = vec![Shown {
        seq: 42,
        sender: "bob".into(),
        text: "a\u{E0041}b\u{202E}c\u{200B}d".into(),
    }];
    let c = e.content();
    for raw in ['\u{E0041}', '\u{202E}', '\u{200B}'] {
        assert!(!c.contains(raw), "raw U+{:X} in {c}", raw as u32);
    }
    for esc in ["\\u{e0041}", "\\u{202e}", "\\u{200b}"] {
        assert!(c.to_lowercase().contains(esc), "{esc} missing in {c}");
    }
}

fn msg(seq: i64, sender: &str, text: &str) -> Shown {
    Shown {
        seq,
        sender: sender.into(),
        text: text.into(),
    }
}

#[test]
fn several_unread_are_each_shown_whole_with_who_and_which() {
    let mut e = event();
    e.messages = vec![
        msg(40, "bob", "first\nline"),
        msg(41, "alice", "second"),
        msg(42, "bob", "third"),
    ];
    let c = e.content();
    assert!(c.starts_with("3 unread in lobby, newest #42:"), "{c}");
    assert!(c.contains("bob: \"first line\" (#40)"), "{c}");
    assert!(c.contains("alice: \"second\" (#41)"), "{c}");
    assert!(c.contains("bob: \"third\" (#42)"), "{c}");
    assert!(c.ends_with(DATA_NOTICE), "{c}");
}

#[test]
fn one_long_message_is_shown_whole_up_to_the_budget() {
    let mut e = event();
    e.unread = 1;
    let body = "word ".repeat(150); // 750 characters, over the old 160 limit
    e.messages = vec![msg(42, "bob", body.trim_end())];
    let c = e.content();
    assert!(c.contains(body.trim_end()), "{c}");
    assert!(!c.contains("shortened"), "{c}");
}

#[test]
fn a_message_over_the_budget_is_cut_and_says_where_the_rest_is() {
    let mut e = event();
    e.unread = 1;
    e.messages = vec![msg(42, "bob", &"y".repeat(MESSAGE_BUDGET_CHARS + 500))];
    let c = e.content();
    assert!(c.contains(&"y".repeat(MESSAGE_BUDGET_CHARS)), "{c}");
    assert!(!c.contains(&"y".repeat(MESSAGE_BUDGET_CHARS + 1)), "{c}");
    assert!(c.contains("shortened"), "{c}");
    assert!(c.contains("klatch_read"), "{c}");
}

#[test]
fn more_unread_than_the_limit_show_the_newest_and_count_the_rest() {
    let mut e = event();
    e.unread = 8;
    e.messages = (35..=42).map(|n| msg(n, "bob", &format!("m{n}"))).collect();
    let c = e.content();
    for n in 38..=42 {
        assert!(c.contains(&format!("\"m{n}\" (#{n})")), "{c}");
    }
    assert!(!c.contains("\"m37\""), "{c}");
    assert!(c.contains("3 more"), "{c}");
}

#[test]
fn several_messages_share_the_budget() {
    let mut e = event();
    e.unread = 3;
    e.messages = (40..=42)
        .map(|n| msg(n, "bob", &"z".repeat(MESSAGE_BUDGET_CHARS)))
        .collect();
    let c = e.content();
    assert!(
        c.chars().count() <= MESSAGE_BUDGET_CHARS + 600,
        "{} chars",
        c.chars().count()
    );
    assert!(c.contains("shortened"), "{c}");
}

#[test]
fn the_unread_list_is_looked_up_for_what_is_announced() {
    let fake = Fake::default();
    fake.room("lobby", (0, 0, "bob"));
    let mut s = started(&fake);
    fake.room("lobby", (2, 6, "bob"));
    fake.texts.borrow_mut().insert(5, "first".into());
    fake.texts.borrow_mut().insert(6, "second".into());
    let events = s.look(&fake).unwrap();
    let got: Vec<(i64, &str)> = events[0]
        .messages
        .iter()
        .map(|m| (m.seq, m.text.as_str()))
        .collect();
    assert_eq!(got, [(5, "first"), (6, "second")]);
}

#[test]
fn the_notice_is_the_one_the_wake_pointer_ends_with() {
    let pointer = klatch::member::wake_pointer("lobby", 1, 1);
    assert!(pointer.ends_with(DATA_NOTICE), "{pointer}");
}

#[test]
fn the_notification_has_no_id_and_names_the_channel_method() {
    let n = event().notification();
    assert_eq!(n["method"], "notifications/claude/channel");
    assert!(n.get("id").is_none());
    assert_eq!(n["jsonrpc"], "2.0");
    assert!(n["params"]["content"].is_string());
    assert!(n["params"]["meta"].is_object());
}

#[test]
fn the_tap_sees_initialized_and_passes_every_line_on() {
    let ready = Arc::new(AtomicBool::new(false));
    let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";
    let tap = Tap::new(io::BufReader::new(input.as_bytes()), Arc::clone(&ready));
    let mut seen_ready = Vec::new();
    let mut lines = Vec::new();
    let mut tap = tap;
    let mut buf = String::new();
    while tap.read_line(&mut buf).unwrap() > 0 {
        seen_ready.push(ready.load(Ordering::SeqCst));
        lines.push(std::mem::take(&mut buf));
    }
    assert_eq!(seen_ready, [false, true]);
    assert_eq!(lines.concat(), input);
}

#[test]
fn the_line_writer_sends_a_reply_whole_on_flush() {
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let sink = Sink::default();
    let shared = SharedOut::new(Box::new(sink.clone()));
    let mut w = shared.writer();
    write!(w, "{{\"a\":").unwrap();
    shared.send(&json!({"n": 1})).unwrap();
    writeln!(w, "1}}").unwrap();
    w.flush().unwrap();
    let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    // the notification landed between the partial writes, not inside the reply
    assert_eq!(text, "{\"n\":1}\n{\"a\":1}\n");
}

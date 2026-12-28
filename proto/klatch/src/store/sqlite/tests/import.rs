//! The storage-level import (#1217): a message comes in with its id, seq and time, and only a holder of the concrete
//! store can do it.

use super::*;
use crate::domain::Attribution;
use crate::store::ImportStore;

fn source_message(id: &str, seq: i64, ts: i64) -> Message {
    Message {
        id: id.to_string(),
        seq,
        sender: "bob".to_string(),
        attribution: Attribution::Verified,
        label: "internal".to_string(),
        body: format!("body {seq}"),
        ts,
        kind: Some("handoff".to_string()),
        payload: Some("opaque".to_string()),
        advisory: false,
        directive: false,
        scope: None,
        refs: Vec::new(),
    }
}

#[test]
fn an_imported_message_keeps_its_id_seq_time_sender_label_and_handoff() {
    let s = store();
    let posted = s
        .import_message("r", &source_message("0ED1D1", 1, 777))
        .unwrap();
    assert_eq!((posted.id.as_str(), posted.seq), ("0ED1D1", 1));
    assert_eq!(
        s.tail("r", 0, 10).unwrap(),
        vec![source_message("0ED1D1", 1, 777)]
    );
}

#[test]
fn imports_must_arrive_in_dense_seq_order() {
    let s = store();
    assert!(matches!(
        s.import_message("r", &source_message("A1", 2, 1)),
        Err(Error::Invalid(_))
    ));
    s.import_message("r", &source_message("A1", 1, 1)).unwrap();
    assert!(matches!(
        s.import_message("r", &source_message("A2", 1, 2)),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.import_message("r", &source_message("A3", 3, 2)),
        Err(Error::Invalid(_))
    ));
    s.import_message("r", &source_message("A2", 2, 2)).unwrap();
    assert_eq!(s.head("r").unwrap(), 2);
}

#[test]
fn a_duplicate_id_is_refused_even_in_another_room_and_nothing_is_written() {
    let s = store();
    s.import_message("r", &source_message("D0P", 1, 1)).unwrap();
    assert!(matches!(
        s.import_message("other", &source_message("D0P", 1, 2)),
        Err(Error::Invalid(_))
    ));
    assert_eq!(s.head("other").unwrap(), 0);
    let minted = s.post(Seat::new("r", "bob"), "x", 3).unwrap();
    assert!(matches!(
        s.import_message("q", &source_message(&minted.id, 1, 4)),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn a_bad_id_or_label_is_refused() {
    let s = store();
    for id in ["", "has space", "semi;colon"] {
        assert!(matches!(
            s.import_message("r", &source_message(id, 1, 1)),
            Err(Error::Invalid(_))
        ));
    }
    let mut m = source_message("0K", 1, 1);
    m.label = String::new();
    assert!(matches!(s.import_message("r", &m), Err(Error::Invalid(_))));
    assert_eq!(s.head("r").unwrap(), 0);
}

#[test]
fn an_import_does_not_make_the_sender_a_member_and_a_normal_post_continues_the_seq() {
    let s = store();
    s.import_message("r", &source_message("A1", 1, 5)).unwrap();
    assert!(s.members("r").unwrap().is_empty());
    let next = s.post(Seat::new("r", "carol"), "after", 9).unwrap();
    assert_eq!(next.seq, 2);
}

#[test]
fn the_import_is_not_part_of_the_store_bound_so_the_gateway_and_server_cannot_call_it() {
    // Compile-time shape: `Store` does not require `ImportStore`; the minimal test store is a `Store` without it.
    fn only_store<S: crate::store::Store>(_: &S) {}
    only_store(&crate::store::minimal_store::MinimalStore::default());
    // Source-level: the method is named only in its trait (every crate under proto/ is scanned), its SQLite implementation and these tests.
    let proto = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut hits = Vec::new();
    let mut stack: Vec<_> = std::fs::read_dir(&proto)
        .unwrap()
        .flatten()
        .map(|e| e.path().join("src"))
        .filter(|p| p.is_dir())
        .collect();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "rs")
                && std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("import_message")
            {
                hits.push(
                    path.strip_prefix(&proto)
                        .unwrap()
                        .to_string_lossy()
                        .to_string(),
                );
            }
        }
    }
    hits.sort();
    assert_eq!(
        hits,
        [
            "klatch/src/store/area/import.rs",
            "klatch/src/store/sqlite/api/import.rs",
            "klatch/src/store/sqlite/tests/import.rs",
            "klatch/src/store/sqlite/tests/import_cursor.rs",
            "klatch/src/store/sqlite/tests/settled_asks.rs"
        ],
        "{hits:?}"
    );
}

#[test]
fn the_id_limit_is_64_characters_inclusive() {
    let s = store();
    assert!(matches!(
        s.import_message("r", &source_message(&"A".repeat(65), 1, 1)),
        Err(Error::Invalid(_))
    ));
    s.import_message("r", &source_message(&"A".repeat(64), 1, 1))
        .unwrap();
}

#[test]
fn a_sealed_label_is_sealed_at_rest_on_import_and_opens_back_to_the_original() {
    let s = store();
    s.policy_set("sealed:secret", Some("1"), 1).unwrap();
    s.set_label_keys(
        crate::keys::LabelKeys::new().with("secret", crate::keys::Key::from_bytes([0x33; 32])),
    );
    let mut m = source_message("SEA3ED1", 1, 5);
    m.label = "secret".to_string();
    m.body = "the-sealed-launch-code".to_string();
    m.payload = Some("the-sealed-payload".to_string());
    s.import_message("r", &m).unwrap();
    let (body, payload): (String, String) = s
        .conn
        .query_row(
            "SELECT body,payload FROM messages WHERE mid='SEA3ED1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(
        body.starts_with("klatch-sealed:1:") && !body.contains("launch-code"),
        "{body}"
    );
    assert!(
        payload.starts_with("klatch-sealed:1:") && !payload.contains("sealed-payload"),
        "{payload}"
    );
    assert_eq!(s.tail("r", 0, 10).unwrap(), vec![m]);
}

#[test]
fn a_negative_or_future_timestamp_is_refused_and_nothing_is_written() {
    let s = store();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for ts in [-1, now + 2 * 86_400, now + 10 * 60] {
        assert!(matches!(
            s.import_message("r", &source_message("T1", 1, ts)),
            Err(Error::Invalid(_))
        ));
    }
    assert_eq!(s.head("r").unwrap(), 0);
    s.import_message("r", &source_message("T1", 1, 0)).unwrap();
    s.import_message("r", &source_message("T2", 2, now))
        .unwrap();
}

#[test]
fn the_archived_kind_is_refused_because_it_would_be_a_tombstone_with_no_archive() {
    let s = store();
    let mut m = source_message("K1", 1, 1);
    m.kind = Some("archived".to_string());
    assert!(matches!(s.import_message("r", &m), Err(Error::Invalid(_))));
    assert_eq!(s.head("r").unwrap(), 0);
}

#[test]
fn a_bulk_import_restores_many_messages_in_order_in_one_call() {
    let s = store();
    let batch: Vec<Message> = (1..=5)
        .map(|n| source_message(&format!("B{n}"), n, 100 + n))
        .collect();
    let posted = s.import_messages("r", &batch).unwrap();
    assert_eq!(
        posted
            .iter()
            .map(|p| (p.id.as_str(), p.seq))
            .collect::<Vec<_>>(),
        [("B1", 1), ("B2", 2), ("B3", 3), ("B4", 4), ("B5", 5)]
    );
    assert_eq!(s.tail("r", 0, 10).unwrap(), batch);
    assert!(s.members("r").unwrap().is_empty());
    // an empty batch is a no-op
    assert!(s.import_messages("r", &[]).unwrap().is_empty());
    // a later batch continues the log
    s.import_messages("r", &[source_message("B6", 6, 200)])
        .unwrap();
    assert_eq!(s.head("r").unwrap(), 6);
}

#[test]
fn a_bulk_import_is_all_or_nothing() {
    let s = store();
    s.import_message("r", &source_message("KEEP", 1, 1))
        .unwrap();
    let mut bad = source_message("C2", 3, 1);
    bad.label = String::new();
    let cases: Vec<(&str, Vec<Message>)> = vec![
        (
            "gap",
            vec![source_message("C1", 2, 1), source_message("C2", 4, 1)],
        ),
        (
            "dup in batch",
            vec![source_message("C1", 2, 1), source_message("C1", 3, 1)],
        ),
        (
            "dup in store",
            vec![source_message("C1", 2, 1), source_message("KEEP", 3, 1)],
        ),
        ("bad label", vec![source_message("C1", 2, 1), bad]),
        ("wrong start", vec![source_message("C1", 5, 1)]),
    ];
    for (name, batch) in cases {
        assert!(
            matches!(s.import_messages("r", &batch), Err(Error::Invalid(_))),
            "{name}"
        );
        assert_eq!(s.head("r").unwrap(), 1, "{name}");
        assert_eq!(s.tail("r", 0, 10).unwrap().len(), 1, "{name}");
    }
    // the store still takes the right batch afterwards
    s.import_messages("r", &[source_message("C1", 2, 1)])
        .unwrap();
    assert_eq!(s.head("r").unwrap(), 2);
}

#[test]
fn a_time_within_the_skew_allowance_is_kept_and_one_past_it_is_refused() {
    let s = store();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert!(matches!(
        s.import_message("r", &source_message("S1", 1, now + 6 * 60)),
        Err(Error::Invalid(_))
    ));
    s.import_message("r", &source_message("S1", 1, now + 3 * 60))
        .unwrap();
}

fn placeholder(label: &str) -> String {
    format!("[sealed: this {label} message needs the {label} key, which you do not hold]")
}

#[test]
fn a_sealed_placeholder_body_or_payload_is_refused_and_nothing_is_written() {
    let s = store();
    let mut m = source_message("P1", 1, 1);
    m.body = placeholder("internal");
    assert!(matches!(s.import_message("r", &m), Err(Error::Invalid(_))));
    let mut m = source_message("P1", 1, 1);
    m.payload = Some(placeholder("internal"));
    assert!(matches!(s.import_message("r", &m), Err(Error::Invalid(_))));
    // inside a batch the placeholder rolls the whole batch back
    let mut bad = source_message("P3", 2, 1);
    bad.body = placeholder("internal");
    let batch = [source_message("P2", 1, 1), bad];
    assert!(matches!(
        s.import_messages("r", &batch),
        Err(Error::Invalid(_))
    ));
    assert_eq!(s.head("r").unwrap(), 0);
}

#[test]
fn a_real_message_that_only_mentions_sealed_still_imports() {
    let s = store();
    for (i, body) in [
        "the [sealed: note is a placeholder",
        "[sealed: this internal message needs the internal key, which you do not hold] and more",
        "sealed",
        "[sealed: this other message needs the other key, which you do not hold]",
    ]
    .iter()
    .enumerate()
    {
        let mut m = source_message(&format!("M{i}"), i as i64 + 1, 1);
        m.body = (*body).to_string();
        s.import_message("r", &m).unwrap();
    }
}

#[test]
fn an_id_outside_the_minted_alphabet_is_refused() {
    let s = store();
    for id in [
        "abc", "A1b", "aBC1", "A1I", "A1L", "A1O", "A1U", "A_1", "A-1",
    ] {
        assert!(
            matches!(
                s.import_message("r", &source_message(id, 1, 1)),
                Err(Error::Invalid(_))
            ),
            "{id}"
        );
    }
    assert_eq!(s.head("r").unwrap(), 0);
    s.import_message(
        "r",
        &source_message("0123456789ABCDEFGHJKMNPQRSTVWXYZ", 1, 1),
    )
    .unwrap();
}

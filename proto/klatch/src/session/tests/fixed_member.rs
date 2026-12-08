//! #107: a session whose member is fixed by its transport (an ssh forced command) refuses any request that tries to
//! say who is calling. Other sessions keep the old rule: such a field has no effect (PROTOCOL.md).

use super::*;

fn run_fixed(g: &Gateway<SqliteStore>, who: &Principal, lines: &[Value]) -> Vec<ServerFrame> {
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut out = Vec::new();
    let config = SessionConfig::default();
    Session::new(g, who, &config)
        .fixed_member()
        .serve(Cursor::new(input), &mut out)
        .unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| decode_server_line(l).unwrap())
        .collect()
}

fn refused_rule(frames: &[ServerFrame], id: &str) -> Option<String> {
    frames.iter().find_map(|f| match f {
        ServerFrame::Refusal {
            request: Some(r),
            rule,
            ..
        } if r == id => Some(rule.clone()),
        _ => None,
    })
}

#[test]
fn a_request_naming_a_member_or_a_sender_is_refused_and_nothing_is_posted() {
    let g = gateway();
    let frames = run_fixed(
        &g,
        &alice(),
        &[
            req("m", "post", json!({"room":"r","body":"x","member":"bob"})),
            req("s", "post", json!({"room":"r","body":"x","sender":"bob"})),
            req("f", "post", json!({"room":"r","body":"x","from":"bob"})),
            req("a", "post", json!({"room":"r","body":"x","as":"bob"})),
            req("i", "post", json!({"room":"r","body":"x","Identity":"bob"})),
            req(
                "t",
                "post",
                json!({"room":"r","body":"x","attribution":"verified"}),
            ),
        ],
    );
    for id in ["m", "s", "f", "a", "i", "t"] {
        assert_eq!(
            refused_rule(&frames, id).as_deref(),
            Some("member-fixed"),
            "{id}"
        );
        let (ok, _, err) = response(&frames, id);
        assert!(!ok);
        assert_eq!(err.unwrap().0, "refused");
    }
    // nothing reached the store: the room was never made
    g.join(&bob(), "r").unwrap();
    assert!(g.read(&bob(), "r", true).unwrap().is_empty());
}

#[test]
fn a_plain_request_still_works_and_posts_as_the_fixed_member() {
    let g = gateway();
    let frames = run_fixed(
        &g,
        &alice(),
        &[req("p", "post", json!({"room":"r","body":"hello"}))],
    );
    assert!(response(&frames, "p").0);
    g.join(&bob(), "r").unwrap();
    let read = g.read(&bob(), "r", true).unwrap();
    assert_eq!(read[0].sender, "alice");
}

/// Every wire method with the names of its params, from the one list of them (`proto/wire/methods.json`, #1069),
/// which `tests/wire_methods.rs` holds to the params the session reads.
fn wire_methods() -> Vec<(String, Vec<String>)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../wire/methods.json");
    let list: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let name = |v: &Value| v["name"].as_str().unwrap().to_string();
    list["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let params = m["params"].as_array().unwrap().iter().map(&name).collect();
            (name(m), params)
        })
        .collect()
}

#[test]
fn no_wire_method_has_a_param_that_a_fixed_session_takes_for_an_identity_claim() {
    // #2347: `could_answer` takes a `member` and was refused as a forgery, so it could not be called at all
    for (method, names) in wire_methods() {
        let g = gateway();
        let params: serde_json::Map<String, Value> =
            names.iter().map(|n| (n.clone(), json!("bob"))).collect();
        let frames = run_fixed(&g, &alice(), &[req("w", &method, Value::Object(params))]);
        // another rule may refuse the call (`review_next` is the reviewer's); only this one is about who is calling
        let rule = refused_rule(&frames, "w");
        assert_ne!(rule.as_deref(), Some("member-fixed"), "{method} {names:?}");
        let kept = g.my_refusals(&alice(), 10).unwrap();
        assert!(
            kept.iter().all(|r| r.rule != "member-fixed"),
            "{method}: {kept:?}"
        );
    }
}

#[test]
fn a_method_without_a_member_param_still_refuses_one() {
    let methods = wire_methods();
    let without: Vec<_> = methods
        .iter()
        .filter(|(_, names)| !names.iter().any(|n| n == "member"))
        .collect();
    assert!(without.len() > 20, "{without:?}");
    for (method, _) in without {
        let g = gateway();
        let frames = run_fixed(&g, &alice(), &[req("w", method, json!({"member":"bob"}))]);
        assert_eq!(
            refused_rule(&frames, "w").as_deref(),
            Some("member-fixed"),
            "{method}"
        );
    }
}

#[test]
fn could_answer_runs_on_a_fixed_session_and_records_no_forgery() {
    let g = gateway();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    let seq = g.post(&bob(), "r", "seeking: a review").unwrap().seq;
    // asked more often than the breaker tolerates forgeries: none of these is one
    let checks: Vec<Value> = (0..6)
        .map(|i| {
            req(
                &format!("c{i}"),
                "could_answer",
                json!({"room":"r","member":"alice","ask":seq}),
            )
        })
        .collect();
    let frames = run_fixed(&g, &alice(), &checks);
    for i in 0..6 {
        let id = format!("c{i}");
        assert_eq!(refused_rule(&frames, &id), None, "{id}");
        let (ok, result, err) = response(&frames, &id);
        assert!(ok, "{err:?}");
        assert_eq!(result.unwrap()["could"], json!(true));
    }
    assert!(g.my_refusals(&alice(), 10).unwrap().is_empty());
    g.post(&alice(), "r", "not stopped").unwrap();
}

#[test]
fn another_identity_field_beside_the_target_of_could_answer_is_still_refused() {
    let g = gateway();
    let frames = run_fixed(
        &g,
        &alice(),
        &[req(
            "c",
            "could_answer",
            json!({"room":"r","member":"alice","ask":1,"sender":"bob"}),
        )],
    );
    assert_eq!(refused_rule(&frames, "c").as_deref(), Some("member-fixed"));
}

#[test]
fn a_member_param_that_is_the_target_of_the_method_is_not_a_claim_of_identity() {
    let g = gateway();
    g.join(&alice(), "r").unwrap();
    g.join(&alice(), "via").unwrap();
    // `invite` names the member it invites: a target, not a caller
    let frames = run_fixed(
        &g,
        &alice(),
        &[req(
            "inv",
            "invite",
            json!({"member":"bob","room":"r","via":"via"}),
        )],
    );
    assert_eq!(refused_rule(&frames, "inv"), None);
}

#[test]
fn without_the_fixed_member_a_member_field_still_has_no_effect() {
    let g = gateway();
    let frames = run(
        &g,
        &alice(),
        &[req(
            "p",
            "post",
            json!({"room":"r","body":"x","member":"bob"}),
        )],
    );
    assert_eq!(refused_rule(&frames, "p"), None);
}

#[test]
fn a_member_fixed_refusal_is_kept_in_the_refusals_without_the_claimed_name() {
    let g = gateway();
    let _ = run_fixed(
        &g,
        &alice(),
        &[req(
            "m",
            "post",
            json!({"room":"r","body":"x","member":"mallory-the-forger"}),
        )],
    );
    let kept = g.my_refusals(&alice(), 10).unwrap();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        (kept[0].member.as_str(), kept[0].rule.as_str()),
        ("alice", "member-fixed")
    );
    let shown = format!("{kept:?}");
    assert!(!shown.contains("mallory"), "{shown}");
}

#[test]
fn five_member_fixed_refusals_trip_the_breaker_for_that_member_only() {
    let g = gateway();
    let forged: Vec<Value> = (0..5)
        .map(|i| {
            req(
                &format!("f{i}"),
                "post",
                json!({"room":"r","body":"x","sender":"bob"}),
            )
        })
        .collect();
    let _ = run_fixed(&g, &alice(), &forged);
    let e = g.post(&alice(), "r", "innocent").unwrap_err();
    assert!(
        matches!(&e, crate::domain::Error::Refused { rule, .. } if rule == "breaker"),
        "{e:?}"
    );
    g.post(&bob(), "r", "others are unaffected").unwrap();
}

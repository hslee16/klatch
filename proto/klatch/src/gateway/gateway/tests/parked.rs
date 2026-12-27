use super::*;
use crate::domain::Parked;

#[test]
fn a_parked_post_parks_its_sender_and_any_other_post_ends_it() {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    g.post(
        &alice(),
        "r",
        "parked: waiting on the nightly build, back by 3h",
    )
    .unwrap();
    let who = g.who(&bob(), "r").unwrap();
    let p = who[0].parked.as_ref().expect("alice is parked");
    assert_eq!(p.why, "waiting on the nightly build");
    assert_eq!(p.back_by, 1_000 + 3 * 3600);
    t.set(1_100);
    g.post(&alice(), "r", "back, the build is done").unwrap();
    assert!(g.who(&bob(), "r").unwrap()[0].parked.is_none());
}

#[test]
fn a_parked_member_stays_on_the_board_past_the_hide_window_until_the_return_time() {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    g.post(&alice(), "r", "parked: reviewing, back by 2h")
        .unwrap();
    t.set(1_000 + 3600);
    let b = g.board(&bob(), "r").unwrap();
    let a = b
        .members
        .iter()
        .find(|m| m.name == "alice")
        .expect("listed while parked");
    assert!(a.parked.is_some());
    assert_eq!(b.stale_members, 0);
    t.set(1_000 + 2 * 3600 + 1);
    let b = g.board(&bob(), "r").unwrap();
    assert!(
        b.members.iter().all(|m| m.name != "alice"),
        "after the return time it is hidden like any quiet member"
    );
    assert_eq!(b.stale_members, 1);
}

#[test]
fn a_stop_with_background_work_parks_the_member_and_a_later_stop_with_none_ends_it() {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    g.record_stop(&alice(), 2, 1).unwrap();
    let p: Parked = g.who(&bob(), "r").unwrap()[0].parked.clone().unwrap();
    assert_eq!(p.why, "2 background tasks, 1 cron");
    assert_eq!(p.back_by, 1_000 + crate::domain::PARKED_DEFAULT_SECS);
    t.set(1_500);
    g.record_stop(&alice(), 0, 0).unwrap();
    assert!(g.who(&bob(), "r").unwrap()[0].parked.is_none());
}

#[test]
fn a_hook_that_runs_is_a_sign_of_life_and_ends_the_park() {
    let (g, _t) = timed();
    g.join(&alice(), "r").unwrap();
    g.record_stop(&alice(), 1, 0).unwrap();
    assert!(g.who(&bob(), "r").unwrap()[0].parked.is_some());
    g.sign_of_life(&alice()).unwrap();
    assert!(g.who(&bob(), "r").unwrap()[0].parked.is_none());
}

#[test]
fn an_idle_machine_status_member_stays_on_the_board_past_ten_minutes_until_the_long_window() {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    g.set_machine_status(&alice(), "idle").unwrap();
    t.set(1_000 + 1800);
    let b = g.board(&bob(), "r").unwrap();
    assert!(b.members.iter().any(|m| m.name == "alice"), "listed idle");
    assert_eq!(b.stale_members, 0);
    t.set(1_000 + crate::domain::MEMBER_RETENTION_SECS + 1);
    let b = g.board(&bob(), "r").unwrap();
    assert!(b.members.iter().all(|m| m.name != "alice"));
    assert_eq!(b.stale_members, 1);
}

#[test]
fn a_member_whose_session_ended_is_hidden_after_ten_minutes_as_before() {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    g.set_machine_status(&alice(), "idle").unwrap();
    g.set_status(&alice(), "r", crate::domain::SESSION_END_STATUS)
        .unwrap();
    t.set(1_000 + 1800);
    let b = g.board(&bob(), "r").unwrap();
    assert!(b.members.iter().all(|m| m.name != "alice"));
}

/// alice claims for the default ttl and then says it waits for two hours.
fn declared(g: &Gateway<SpyStore>) {
    g.join(&alice(), "r").unwrap();
    g.claim(&alice(), "r", &ClaimSpec::new("src/x", 600, ""))
        .unwrap();
    g.post(&alice(), "r", "parked: waiting on CI, back by 2h")
        .unwrap();
}

fn parked_and_left(g: &Gateway<SpyStore>) -> (Option<String>, i64) {
    let who = g.who(&bob(), "r").unwrap();
    let why = who
        .iter()
        .find(|m| m.name == "alice")
        .and_then(|m| m.parked.as_ref().map(|p| p.why.clone()));
    let claims = g.claims(&bob(), "r").unwrap();
    (why, claims[0].expires - 1_000)
}

#[test]
fn the_end_of_the_turn_that_declared_a_park_keeps_it_and_its_claims() {
    let (g, _t) = timed();
    declared(&g);
    let held = (Some("waiting on CI".to_string()), 7_200);
    // the tool call that posted, then the stop: with and without background work
    g.sign_of_life(&alice()).unwrap();
    g.record_hook_run(&alice(), "PostToolUse", 0).unwrap();
    assert_eq!(parked_and_left(&g), held);
    g.record_stop(&alice(), 0, 0).unwrap();
    assert_eq!(parked_and_left(&g), held);
    g.record_stop(&alice(), 1, 0).unwrap();
    g.record_hook_run(&alice(), "Stop", 0).unwrap();
    assert_eq!(parked_and_left(&g), held);
}

#[test]
fn a_new_prompt_or_session_start_ends_a_declared_park() {
    for event in ["UserPromptSubmit", "SessionStart"] {
        let (g, _t) = timed();
        declared(&g);
        g.record_hook_run(&alice(), event, 0).unwrap();
        assert_eq!(parked_and_left(&g), (None, 600), "{event}");
    }
}

#[test]
fn a_declared_park_past_its_return_time_does_not_block_a_stop_park() {
    let (g, t) = timed();
    declared(&g);
    t.set(1_000 + 3 * 3600);
    g.record_stop(&alice(), 1, 0).unwrap();
    let who = g.who(&bob(), "r").unwrap();
    assert_eq!(who[0].parked.as_ref().unwrap().why, "1 background task");
}

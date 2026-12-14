//! #2846: an unanswered, unclaimed ask whose asker has ended (status done, as `SessionEnd` writes it) is marked
//! "asker gone" after an hour and leaves the board after a day; `board --all` and the history keep it. An ask of a
//! live asker never expires. Orphaned tasks of an ended member follow the same rule. The clock is the test clock.

use super::*;
use crate::domain::{SESSION_END_STATUS, age_hm, render_board, render_board_all};

const HOUR: i64 = 3_600;

fn world() -> (Gateway<SpyStore>, std::rc::Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    for who in [alice(), bob()] {
        g.join(&who, "r").unwrap();
    }
    (g, t)
}

fn boards(g: &Gateway<SpyStore>, t: &std::cell::Cell<i64>) -> (String, String) {
    let b = g.board(&bob(), "r").unwrap();
    (render_board(&b, t.get()), render_board_all(&b, t.get()))
}

#[test]
fn an_ask_two_hours_old_from_an_ended_asker_shows_asker_gone() {
    let (g, t) = world();
    g.post(&alice(), "r", "seeking: whose is the job").unwrap();
    g.set_status(&alice(), "r", SESSION_END_STATUS).unwrap();
    t.set(t.get() + 2 * HOUR);
    let (short, _) = boards(&g, &t);
    assert!(short.contains("asker gone"), "{short}");
    assert!(short.contains("whose is the job"), "{short}");
}

#[test]
fn an_ask_half_an_hour_old_from_an_ended_asker_is_not_yet_marked() {
    let (g, t) = world();
    g.post(&alice(), "r", "seeking: whose is the job").unwrap();
    g.set_status(&alice(), "r", SESSION_END_STATUS).unwrap();
    t.set(t.get() + HOUR / 2);
    let (short, _) = boards(&g, &t);
    assert!(!short.contains("asker gone"), "{short}");
}

#[test]
fn an_ask_25_hours_old_from_an_ended_asker_leaves_the_board_but_board_all_lists_it() {
    let (g, t) = world();
    g.post(&alice(), "r", "seeking: whose is the job").unwrap();
    g.set_status(&alice(), "r", SESSION_END_STATUS).unwrap();
    t.set(t.get() + 25 * HOUR);
    let (short, all) = boards(&g, &t);
    assert!(!short.contains("whose is the job"), "{short}");
    assert!(short.contains("no open asks"), "{short}");
    assert!(all.contains("whose is the job"), "{all}");
    assert!(all.contains("asker gone"), "{all}");
    assert!(
        g.open_asks(&bob(), "r").unwrap().len() == 1,
        "history keeps it"
    );
}

#[test]
fn an_ask_of_a_live_asker_never_expires() {
    let (g, t) = world();
    g.post(&alice(), "r", "seeking: whose is the job").unwrap();
    t.set(t.get() + 100 * HOUR);
    let (short, _) = boards(&g, &t);
    assert!(short.contains("whose is the job"), "{short}");
    assert!(!short.contains("asker gone"), "{short}");
}

#[test]
fn a_claimed_ask_of_an_ended_asker_stays() {
    let (g, t) = world();
    g.post(&alice(), "r", "seeking: whose is the job").unwrap();
    let seq = g.open_asks(&bob(), "r").unwrap()[0].seq;
    g.set_status(&alice(), "r", SESSION_END_STATUS).unwrap();
    t.set(t.get() + 25 * HOUR);
    g.claim(&bob(), "r", &ClaimSpec::new(&format!("ask:{seq}"), 200, ""))
        .unwrap();
    let (short, _) = boards(&g, &t);
    assert!(short.contains("whose is the job"), "{short}");
}

#[test]
fn an_orphaned_task_of_an_ended_member_leaves_the_board_after_a_day_but_board_all_lists_it() {
    let (g, t) = world();
    g.post(&alice(), "r", "working: parser").unwrap();
    g.set_status(&alice(), "r", SESSION_END_STATUS).unwrap();
    t.set(t.get() + 2 * HOUR);
    let (short, _) = boards(&g, &t);
    assert!(
        short.contains("parser") && short.contains("orphaned"),
        "{short}"
    );
    t.set(t.get() + 24 * HOUR);
    let (short, all) = boards(&g, &t);
    assert!(!short.contains("parser"), "{short}");
    assert!(all.contains("parser"), "{all}");
}

#[test]
fn ages_print_as_days_and_hours() {
    assert_eq!(age_hm(239_801), "2d 18h");
    assert_eq!(age_hm(2 * 86_400 + 18 * HOUR + 59), "2d 18h");
    assert_eq!(age_hm(5 * HOUR + 3 * 60), "5h 3m");
    assert_eq!(age_hm(12 * 60 + 4), "12m");
    assert_eq!(age_hm(30), "30s");
    assert_eq!(age_hm(-5), "0s");
}

#[test]
fn the_ask_line_shows_the_age_in_days_and_hours_not_seconds() {
    let (g, t) = world();
    g.post(&alice(), "r", "seeking: whose is the job").unwrap();
    t.set(t.get() + 2 * 86_400 + 18 * HOUR);
    let (short, _) = boards(&g, &t);
    assert!(short.contains("unclaimed 2d 18h"), "{short}");
}

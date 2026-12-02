//! The sweep prunes `claim_lapses` past the window once per sweep, not once per lapse (#1702 item 5). The count of
//! prune statements is not exposed, so the test observes it through SQL alone: a temp trigger adds one stale row
//! (long past the window) after each lapse row is inserted and bumps a generation counter; a second trigger logs the
//! generation of every stale row the prune deletes. One prune after the inserts deletes every stale row under one
//! generation; a prune per lapse deletes them under as many generations as lapses.

use super::*;
use crate::domain::LAPSED_WINDOW_SECS;

#[test]
fn a_sweep_of_several_lapses_prunes_past_the_window_once() {
    let s = store();
    s.conn
        .execute_batch(
            "CREATE TEMP TABLE gen(n INTEGER); INSERT INTO gen VALUES(0);
             CREATE TEMP TABLE prune_log(gen INTEGER, path TEXT);
             CREATE TEMP TRIGGER seed_stale AFTER INSERT ON main.claim_lapses WHEN new.expires>0 BEGIN
               UPDATE gen SET n=n+1;
               INSERT INTO main.claim_lapses(room,path,owner,expires,since)
                 VALUES(new.room,'stale'||(SELECT n FROM gen),'x',0,0);
             END;
             CREATE TEMP TRIGGER log_prune BEFORE DELETE ON main.claim_lapses WHEN old.expires=0 BEGIN
               INSERT INTO prune_log VALUES((SELECT n FROM gen), old.path);
             END;",
        )
        .unwrap();
    let now = LAPSED_WINDOW_SECS + 1_000;
    for path in ["a", "b", "c"] {
        s.claim(&ClaimRequest::new(("r", "bob"), path, 10, ""), now)
            .unwrap();
    }
    // one attempt sweeps the three lapsed claims together
    s.claim(
        &ClaimRequest::new(("r", "alice"), "z", 50_000, ""),
        now + 20,
    )
    .unwrap();
    let (stale, gens): (i64, i64) = s
        .conn
        .query_row(
            "SELECT COUNT(*), COUNT(DISTINCT gen) FROM prune_log",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        stale, 3,
        "the prune must have run and cleared the stale rows"
    );
    assert_eq!(gens, 1, "one prune per sweep, not one per lapse");
}

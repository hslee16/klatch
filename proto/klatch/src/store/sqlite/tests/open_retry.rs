//! The retry of a contended open and the row counts `klatch doctor` reads (#2303): each test pins one thing a mutant
//! of `retry_while_busy`, `backoff_ms` or `read_growth` once got away with (see proto/MUTANTS-RESULTS.md).

use super::super::connect::{backoff_ms, retry_while_busy};
use super::*;
use crate::domain::Error;
use std::time::{Duration, Instant};

#[test]
fn the_pause_before_a_retry_doubles_from_two_ms_and_carries_a_jitter_of_the_process_and_attempt() {
    // step 2, 4, 8, 16, 32, 32 ms; jitter (pid * 7 + attempt * 13) % 5
    let pid0: Vec<u64> = (0..6).map(|a| backoff_ms(a, 0)).collect();
    assert_eq!(pid0, [2, 7, 9, 20, 34, 32]);
    let pid1: Vec<u64> = (0..6).map(|a| backoff_ms(a, 1)).collect();
    assert_eq!(pid1, [4, 4, 11, 17, 36, 34]);
    // the doubling stops growing past attempt 4 however many retries went before
    assert_eq!(backoff_ms(1000, 1), 34); // the 32 ms step plus the jitter of pid 1, attempt 1000: (7 + 13000) % 5 = 2
}

#[test]
fn a_busy_open_is_tried_again_until_it_succeeds() {
    let mut calls = 0;
    let started = Instant::now();
    let r = retry_while_busy(Duration::from_secs(5), || {
        calls += 1;
        if calls < 4 {
            Err(Error::Busy("locked".into()))
        } else {
            Ok(calls)
        }
    });
    assert_eq!(r.unwrap(), 4);
    assert_eq!(calls, 4);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn an_error_that_is_not_busy_is_returned_at_once_without_a_retry() {
    let mut calls = 0;
    let r: crate::domain::Result<()> = retry_while_busy(Duration::from_secs(5), || {
        calls += 1;
        Err(Error::Backend("wrong key".into()))
    });
    assert!(matches!(r, Err(Error::Backend(_))));
    assert_eq!(calls, 1);
}

#[test]
fn a_busy_open_gives_up_only_after_the_limit_and_not_long_after_it() {
    let limit = Duration::from_millis(200);
    let mut calls = 0u64;
    let started = Instant::now();
    let r: crate::domain::Result<()> = retry_while_busy(limit, || {
        calls += 1;
        Err(Error::Busy("locked".into()))
    });
    let took = started.elapsed();
    assert!(matches!(r, Err(Error::Busy(_))));
    assert!(took >= limit, "gave up after {took:?}, before the limit");
    assert!(took < Duration::from_secs(1), "waited {took:?}");
    // pauses of 2 to 36 ms fill 200 ms with 6 to 20 tries; a pause that never grew would make about fifty
    assert!((6..=20).contains(&calls), "{calls} tries");
}

#[test]
fn a_zero_limit_tries_once() {
    let mut calls = 0;
    let r: crate::domain::Result<()> = retry_while_busy(Duration::ZERO, || {
        calls += 1;
        Err(Error::Busy("locked".into()))
    });
    assert!(r.is_err());
    assert_eq!(calls, 1);
}

#[test]
fn growth_counts_the_rows_of_a_store_that_has_them() {
    let d = crate::store::test_dir::TestDir::new("growth-rows");
    let db = d.join("rooms.db");
    let key = crate::store::insecure_test_key();
    {
        let s = SqliteStore::open(&db, &key).unwrap();
        s.post(Seat::new("r", "bob"), "a", 1).unwrap();
        s.post(Seat::new("r", "bob"), "b", 2).unwrap();
    }
    let growth = SqliteStore::read_growth(&db, &key).unwrap();
    let get = |l: &str| growth.iter().find(|(n, _)| *n == l).unwrap().1;
    assert_eq!(get("messages"), 2, "{growth:?}");
    assert_eq!(growth.len(), 4);
}

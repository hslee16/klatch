//! Pins for the lapse record and the batched deadlock-mark read (#1757, follow-ups of #1620): the prune boundary of
//! `claim_lapses`, the window edges and room isolation of `note_lapsed_yield_ends`, its equivalence with the per-lapse
//! `note_yield_end` it replaced, and that the read is bounded by the lapses of the sweep, not by every mark stored.

use super::*;
use crate::domain::{LAPSED_WINDOW_SECS, YIELD_WINDOW_SECS};
use crate::store::sqlite::claim_lapses::Lapsed;

const W: i64 = LAPSED_WINDOW_SECS;
const NOW: i64 = 10_000;

fn take(s: &SqliteStore, (room, who, path): (&str, &str, &str), ttl: i64, now: i64) {
    s.claim(&ClaimRequest::new((room, who), path, ttl, ""), now)
        .unwrap();
}

fn lapse_row(s: &SqliteStore, path: &str, expires: i64) {
    s.conn
        .execute(
            "INSERT INTO claim_lapses(room,path,owner,expires,since) VALUES('r',?1,'bob',?2,0)",
            params![path, expires],
        )
        .unwrap();
}

fn lapse_paths(s: &SqliteStore) -> Vec<String> {
    s.rows("SELECT path FROM claim_lapses ORDER BY path", [], |r| {
        r.get(0)
    })
    .unwrap()
}

fn mark(s: &SqliteStore, room: &str, member: &str, ts: i64) {
    s.conn
        .execute(
            "INSERT OR REPLACE INTO claim_yields(room,member,path,ts,taker) VALUES(?1,?2,'',?3,'')",
            params![room, member, ts],
        )
        .unwrap();
}

fn yields(s: &SqliteStore) -> Vec<(String, String, String, i64, String)> {
    s.rows(
        "SELECT room,member,path,ts,taker FROM claim_yields ORDER BY room,member,path",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .unwrap()
}

fn lapsed(room: &str, owner: &str, path: &str, expires: i64) -> Lapsed {
    Lapsed {
        passive: false,
        room: room.into(),
        path: path.into(),
        owner: owner.into(),
        scope: String::new(),
        held: 1,
        expires,
        since: 0,
    }
}

// the prune boundary of claim_lapses

#[test]
fn housekeeping_deletes_a_lapse_row_ending_exactly_a_window_ago_and_keeps_the_next_second() {
    let s = store();
    lapse_row(&s, "edge", NOW - W);
    lapse_row(&s, "inside", NOW - W + 1);
    s.prune_members(1_000_000, NOW).unwrap();
    assert_eq!(lapse_paths(&s), ["inside"]);
}

#[test]
fn the_sweep_deletes_a_lapse_row_ending_exactly_a_window_ago_and_keeps_the_next_second() {
    let s = store();
    lapse_row(&s, "edge", NOW - W);
    lapse_row(&s, "inside", NOW - W + 1);
    take(&s, ("r", "alice", "x"), 50_000, NOW);
    assert_eq!(lapse_paths(&s), ["inside"]);
}

// the window edges of the batched mark read, through a real sweep

/// bob's claim `job` lapses at 100; a mark at `ts`; a sweep at 150. Whether `job` was marked as ended.
fn marked_after_sweep(ts: i64) -> bool {
    let s = store();
    take(&s, ("r", "bob", "job"), 100, 0);
    mark(&s, "r", "bob", ts);
    take(&s, ("r", "alice", "x"), 50_000, 150);
    yields(&s).iter().any(|y| y.2 == "job")
}

#[test]
fn a_mark_exactly_a_window_before_the_lease_end_marks_the_lapse() {
    assert!(marked_after_sweep(100 - YIELD_WINDOW_SECS));
}

#[test]
fn a_mark_a_second_before_that_does_not() {
    assert!(!marked_after_sweep(100 - YIELD_WINDOW_SECS - 1));
}

#[test]
fn a_mark_exactly_at_the_lease_end_marks_the_lapse() {
    assert!(marked_after_sweep(100));
}

#[test]
fn a_mark_a_second_after_the_lease_end_does_not() {
    assert!(!marked_after_sweep(101));
}

// room and member isolation

#[test]
fn a_mark_in_one_room_never_marks_a_lapse_in_another() {
    let s = store();
    take(&s, ("b", "bob", "job"), 100, 0);
    mark(&s, "a", "bob", 50);
    take(&s, ("b", "alice", "x"), 50_000, 150);
    assert!(yields(&s).iter().all(|y| y.2 != "job"), "{:?}", yields(&s));
}

#[test]
fn a_mark_of_another_member_never_marks_a_lapse() {
    let s = store();
    take(&s, ("r", "bob", "job"), 100, 0);
    mark(&s, "r", "dave", 50);
    take(&s, ("r", "alice", "x"), 50_000, 150);
    assert!(yields(&s).iter().all(|y| y.2 != "job"));
}

#[test]
fn a_standing_overwrite_row_is_not_a_mark() {
    // only a row with an empty path is a deadlock mark
    let s = store();
    take(&s, ("r", "bob", "job"), 100, 0);
    s.conn
        .execute(
            "INSERT INTO claim_yields(room,member,path,ts,taker) VALUES('r','bob','other',50,'')",
            [],
        )
        .unwrap();
    take(&s, ("r", "alice", "x"), 50_000, 150);
    assert!(yields(&s).iter().all(|y| y.2 != "job"));
}

// the batched read against the per-lapse read it replaced

/// A small deterministic generator, so a failing seed can be replayed.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

const ROOMS: [&str; 3] = ["r1", "r2", "r3"];
const MEMBERS: [&str; 3] = ["m1", "m2", "m3"];

/// One to eight lapses in random rooms of random owners, ending within thirty seconds of each other.
fn random_lapses(g: &mut Lcg) -> Vec<Lapsed> {
    let mut lapses = Vec::new();
    for i in 0..(1 + g.next(8)) {
        let (room, owner) = (ROOMS[g.next(3) as usize], MEMBERS[g.next(3) as usize]);
        let expires = 1000 + g.next(30) as i64;
        lapses.push(lapsed(room, owner, &format!("p{i}"), expires));
    }
    lapses
}

/// A mark instant on or next to the window edge of the lapse `near`, or anywhere.
fn mark_ts_near(g: &mut Lcg, near: &Lapsed) -> i64 {
    match g.next(6) {
        0 => near.expires - YIELD_WINDOW_SECS - 1,
        1 => near.expires - YIELD_WINDOW_SECS,
        2 => near.expires,
        3 => near.expires + 1,
        4 => near.expires - g.next(YIELD_WINDOW_SECS as u64) as i64,
        _ => 500 + g.next(1200) as i64,
    }
}

/// A deadlock mark in both stores, and by a coin a standing row of the same member beside it.
fn mark_both(g: &mut Lcg, stores: [&SqliteStore; 2], (room, member, ts): (&str, &str, i64)) {
    for s in stores {
        mark(s, room, member, ts);
        if g.next(2) == 0 {
            s.conn
                .execute(
                    "INSERT OR IGNORE INTO claim_yields(room,member,path,ts,taker) VALUES(?1,?2,'pre',?3,'t')",
                    params![room, member, ts],
                )
                .unwrap();
        }
    }
}

/// Marks for most members of every room, each near a random lapse.
fn mark_most_members(g: &mut Lcg, stores: [&SqliteStore; 2], lapses: &[Lapsed]) {
    for room in ROOMS {
        for member in MEMBERS {
            if g.next(3) == 0 {
                continue;
            }
            let near = &lapses[g.next(lapses.len() as u64) as usize];
            let ts = mark_ts_near(g, near);
            mark_both(g, stores, (room, member, ts));
        }
    }
}

/// Replace the yields of `to` with those of `from`: the generator wrote them differing only by its coin.
fn copy_yields(from: &SqliteStore, to: &SqliteStore) {
    to.conn.execute("DELETE FROM claim_yields", []).unwrap();
    for (room, member, path, ts, taker) in yields(from) {
        to.conn
            .execute(
                "INSERT INTO claim_yields(room,member,path,ts,taker) VALUES(?1,?2,?3,?4,?5)",
                params![room, member, path, ts, taker],
            )
            .unwrap();
    }
}

/// End the yields of `lapses` one lapse at a time, the way the batched read replaced.
fn end_per_lapse(s: &SqliteStore, lapses: &[Lapsed]) {
    for l in lapses {
        s.note_yield_end(&l.room, (&l.owner, &l.path), l.expires)
            .unwrap();
    }
}

#[test]
fn the_batched_read_ends_the_same_yields_as_the_per_lapse_read_on_random_data() {
    for seed in 0..400u64 {
        let mut g = Lcg(seed);
        let (batched, per_lapse) = (store(), store());
        let lapses = random_lapses(&mut g);
        mark_most_members(&mut g, [&batched, &per_lapse], &lapses);
        copy_yields(&batched, &per_lapse);
        batched.note_lapsed_yield_ends(&lapses).unwrap();
        end_per_lapse(&per_lapse, &lapses);
        assert_eq!(yields(&batched), yields(&per_lapse), "seed {seed}");
    }
}

// the read is bounded by the lapses, not by every mark stored

#[test]
fn the_mark_read_does_not_return_stale_marks_or_marks_of_other_rooms() {
    let candidates = |stale: i64| {
        let s = store();
        mark(&s, "r", "bob", 950);
        for i in 0..stale {
            // far outside any window of the lapse, and in rooms the sweep never lapsed
            mark(&s, "r", &format!("old{i}"), 1 + i);
            mark(&s, &format!("room{i}"), "bob", 950);
        }
        s.lapsed_marks(&[lapsed("r", "bob", "job", 1000)]).unwrap()
    };
    let (few, many) = (candidates(2), candidates(200));
    assert_eq!(few.len(), many.len(), "the read grew with the stale marks");
    assert_eq!(many, [("r".to_string(), "bob".to_string(), 950)]);
}

#[test]
fn the_mark_read_still_sees_marks_for_every_room_of_the_sweep() {
    let s = store();
    for room in ["a", "b", "c"] {
        mark(&s, room, "bob", 950);
    }
    let ls = [
        lapsed("a", "bob", "j1", 1000),
        lapsed("c", "bob", "j2", 1005),
    ];
    let mut got = s.lapsed_marks(&ls).unwrap();
    got.sort();
    let rooms: Vec<&str> = got.iter().map(|m| m.0.as_str()).collect();
    assert_eq!(rooms, ["a", "c"]);
}

/// `n` rooms, each with one lapse and one mark: every lapse must end as a yield.
fn many_rooms_all_marked(n: usize) {
    let s = store();
    let rooms: Vec<String> = (0..n).map(|i| format!("room{i}")).collect();
    let ls: Vec<Lapsed> = rooms
        .iter()
        .map(|r| lapsed(r, "bob", "job", 1000))
        .collect();
    for r in &rooms {
        mark(&s, r, "bob", 950);
    }
    s.note_lapsed_yield_ends(&ls).unwrap();
    let ended = yields(&s).iter().filter(|y| y.2 == "job").count();
    assert_eq!(ended, rooms.len());
}

#[test]
fn a_sweep_of_more_rooms_than_one_chunk_marks_each_lapse() {
    // 1501 rooms cross the 500-room chunk three times
    many_rooms_all_marked(1501);
}

#[test]
#[ignore = "about 6 s in a debug build: only the 32766 variable limit of one statement needs it; run with --ignored"]
fn a_sweep_of_more_rooms_than_sqlite_has_variables_marks_each_lapse() {
    many_rooms_all_marked(33_000);
}

#[test]
fn the_room_list_is_deduplicated_so_a_room_is_read_once_across_chunks() {
    // room0 has one lapse, the others two, so a room's two entries straddle the 500 boundary unless deduplicated
    let s = store();
    let mut ls = vec![lapsed("room0", "bob", "a", 1000)];
    for i in 1..600 {
        ls.push(lapsed(&format!("room{i}"), "bob", "a", 1000));
        ls.push(lapsed(&format!("room{i}"), "bob", "b", 1000));
    }
    for i in 0..600 {
        mark(&s, &format!("room{i}"), "bob", 950);
    }
    let got = s.lapsed_marks(&ls).unwrap();
    assert_eq!(got.len(), 600, "a mark was read more than once");
}

/// Run the batched and the per-lapse path over the same rows and compare the resulting yields.
fn same_yields(lapses: &[Lapsed], marks: &[(String, String, i64)], label: &str) {
    let (batched, per_lapse) = (store(), store());
    for s in [&batched, &per_lapse] {
        for (room, member, ts) in marks {
            mark(s, room, member, *ts);
        }
    }
    batched.note_lapsed_yield_ends(lapses).unwrap();
    end_per_lapse(&per_lapse, lapses);
    assert_eq!(yields(&batched), yields(&per_lapse), "{label}");
}

const SPAN_MEMBERS: [&str; 3] = ["m0", "m1", "m2"];

/// `n` rooms of one or two lapses each, owned by random members, ending at one of five instants.
fn span_lapses(g: &mut Lcg, n: usize) -> Vec<Lapsed> {
    let mut lapses = Vec::new();
    for r in 0..n {
        for k in 0..(1 + g.next(2)) {
            let owner = SPAN_MEMBERS[g.next(3) as usize];
            let expires = 2000 + g.next(5) as i64 * 100;
            lapses.push(lapsed(&format!("r{r}"), owner, &format!("p{k}"), expires));
        }
    }
    lapses
}

/// A mark instant on or next to an edge of the span `first..=last` of the lease ends, or anywhere inside it.
fn span_mark_ts(g: &mut Lcg, first: i64, last: i64) -> i64 {
    match g.next(9) {
        0 => first - YIELD_WINDOW_SECS - 1,
        1 => first - YIELD_WINDOW_SECS,
        2 => first - YIELD_WINDOW_SECS + 1,
        3 => last - 1,
        4 => last,
        5 => last + 1,
        6 => first,
        _ => first - YIELD_WINDOW_SECS + g.next((last - first + 600) as u64) as i64,
    }
}

/// Marks for most members of the `n` rooms, then marks in rooms with no lapse and one member marked in several rooms.
fn span_marks(g: &mut Lcg, n: usize, (first, last): (i64, i64)) -> Vec<(String, String, i64)> {
    let mut marks = Vec::new();
    for r in 0..n {
        for member in SPAN_MEMBERS {
            let ts = span_mark_ts(g, first, last);
            if g.next(3) != 0 {
                marks.push((format!("r{r}"), member.to_string(), ts));
            }
        }
    }
    for r in 0..5 {
        marks.push((format!("extra{r}"), "m0".to_string(), last));
        marks.push((format!("extra{r}"), "m1".to_string(), first));
    }
    marks
}

#[test]
fn the_batched_read_matches_the_per_lapse_read_across_chunk_boundaries_and_span_edges() {
    for n in [1usize, 2, 3, 7, 499, 500, 501, 1000, 1001] {
        for seed in 0..3u64 {
            let mut g = Lcg(seed * 1000 + n as u64);
            let lapses = span_lapses(&mut g, n);
            let first = lapses.iter().map(|l| l.expires).min().unwrap();
            let last = lapses.iter().map(|l| l.expires).max().unwrap();
            let marks = span_marks(&mut g, n, (first, last));
            same_yields(&lapses, &marks, &format!("rooms {n} seed {seed}"));
        }
    }
}

#[test]
fn matching_marks_to_lapses_is_linear_not_lapses_times_marks() {
    // 10000 lapses over 5000 holders: a lapses x marks scan would examine 50 million marks (#1761)
    let s = store();
    let ls: Vec<Lapsed> = (0..10_000)
        .map(|i| lapsed("r", &format!("m{}", i % 5000), &format!("p{i}"), 1000))
        .collect();
    for i in 0..5000 {
        mark(&s, "r", &format!("m{i}"), 950);
    }
    crate::store::sqlite::claims::MATCH_WORK.with(|w| w.set(0));
    s.note_lapsed_yield_ends(&ls).unwrap();
    let work = crate::store::sqlite::claims::MATCH_WORK.with(|w| w.get());
    assert!(work <= 4 * (ls.len() + 5000), "examined {work} marks");
    assert_eq!(
        yields(&s).iter().filter(|y| !y.2.is_empty()).count(),
        10_000
    );
}

// the i64 edges (#1769): a lease end or a mark at the extremes must neither overflow nor lose the match. A plain `-`
// in place of `saturating_sub` panics in a debug build and wraps to a huge bound in a release build, which drops the
// mark at i64::MIN; both fail these assertions.

const MAX_MARK: i64 = i64::MAX - 1;

#[test]
fn note_yield_end_at_the_lowest_instant_matches_a_mark_there() {
    let s = store();
    mark(&s, "r", "bob", i64::MIN);
    s.note_yield_end("r", ("bob", "job"), i64::MIN).unwrap();
    assert_eq!(
        yields(&s).iter().filter(|y| y.2 == "job").count(),
        1,
        "{:?}",
        yields(&s)
    );
}

#[test]
fn note_yield_end_at_the_highest_instants_matches_a_mark_there() {
    let s = store();
    mark(&s, "r", "bob", MAX_MARK);
    s.note_yield_end("r", ("bob", "job"), MAX_MARK).unwrap();
    assert!(yields(&s).iter().any(|y| y.2 == "job"));
}

#[test]
fn a_lapse_ending_at_the_lowest_instant_is_marked_by_a_mark_there() {
    let s = store();
    mark(&s, "r", "bob", i64::MIN);
    s.note_lapsed_yield_ends(&[lapsed("r", "bob", "job", i64::MIN)])
        .unwrap();
    assert!(yields(&s).iter().any(|y| y.2 == "job"), "{:?}", yields(&s));
}

#[test]
fn lapsed_marks_returns_marks_at_both_extremes_for_a_sweep_spanning_them() {
    let s = store();
    mark(&s, "r", "a", i64::MIN);
    mark(&s, "r", "b", MAX_MARK);
    let ls = [
        lapsed("r", "a", "p", i64::MIN),
        lapsed("r", "b", "q", MAX_MARK),
    ];
    let mut got = s.lapsed_marks(&ls).unwrap();
    got.sort();
    assert_eq!(
        got,
        [
            ("r".to_string(), "a".to_string(), i64::MIN),
            ("r".to_string(), "b".to_string(), MAX_MARK)
        ]
    );
}

#[test]
fn a_sweep_spanning_the_extremes_marks_both_and_matches_the_per_lapse_path() {
    let ls = [
        lapsed("r", "a", "p", i64::MIN),
        lapsed("r", "b", "q", MAX_MARK),
        lapsed("r", "c", "z", 0),
    ];
    // c has a mark far from its lease end, so it stays unmarked
    let marks = [
        ("r".to_string(), "a".to_string(), i64::MIN),
        ("r".to_string(), "b".to_string(), MAX_MARK),
        ("r".to_string(), "c".to_string(), i64::MIN),
    ];
    same_yields(&ls, &marks, "extremes");
    let s = store();
    for (room, member, ts) in &marks {
        mark(&s, room, member, *ts);
    }
    s.note_lapsed_yield_ends(&ls).unwrap();
    let ended: Vec<String> = yields(&s)
        .into_iter()
        .filter(|y| !y.2.is_empty())
        .map(|y| y.2)
        .collect();
    assert_eq!(ended, ["p", "q"]);
}

// a claim never has an empty path (#1769): the gateway's check_path refuses one, and the store refuses it too, so a
// lapse with an empty path (which would overwrite its own mark row mid-sweep) cannot come out of the claims table

#[test]
fn the_store_refuses_an_explicit_claim_with_an_empty_path() {
    let s = store();
    let err = s
        .claim(&ClaimRequest::new(("r", "bob"), "", 100, ""), NOW)
        .unwrap_err();
    assert!(matches!(err, crate::domain::Error::Invalid(_)), "{err:?}");
    let n: i64 = s
        .conn
        .query_row("SELECT COUNT(*) FROM claims", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn the_store_refuses_a_passive_claim_with_an_empty_path() {
    let s = store();
    let err = s
        .do_passive_claim(&ClaimRequest::new(("r", "bob"), "", 100, ""), NOW)
        .expect_err("refused");
    assert!(matches!(err, crate::domain::Error::Invalid(_)), "{err:?}");
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "empty path")]
fn a_lapse_with_an_empty_path_trips_the_debug_assertion() {
    let s = store();
    s.note_lapsed_yield_ends(&[lapsed("r", "bob", "", 100)])
        .unwrap();
}

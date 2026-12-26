//! The review queue against an independent reference (#3300): a plain list in memory that says what each operation and
//! each read should give. The indexed-read property in `review` compares a statement with itself unindexed, so a change
//! to what a statement asks changes both of its sides; this one does not share a line of SQL with the store.

use super::*;
use crate::store::{NewReview, QueuedReview, ReviewResolution};

const WHO: [&str; 3] = ["alice", "bob", "carol"];
const ROOMS: [&str; 2] = ["v", "w"];
const TARGETS: [&str; 2] = ["open", "other"];
const LABELS: [&str; 2] = ["public", "internal"];

/// One queue row as the reference keeps it: the row a read returns, whether a verdict resolved it, and the last stage of
/// news its requester was told (0 none, 1 waiting, 2 final).
struct Row {
    q: QueuedReview,
    resolved: bool,
    told: u8,
}

impl Row {
    fn waits(&self) -> bool {
        !self.resolved
    }

    fn crossing(&self) -> bool {
        !self.q.to_room.is_empty()
    }
}

#[derive(Default)]
struct Reference {
    /// In the order enqueued, so the id of a row is its index plus one.
    rows: Vec<Row>,
}

impl Reference {
    fn enqueue(&mut self, n: &NewReview, now: i64, cap: Option<(usize, usize)>) -> Option<i64> {
        let same = self.rows.iter().find(|r| {
            r.waits()
                && (r.q.room.as_str(), r.q.seq, r.q.to_label.as_str())
                    == (n.room, n.seq, n.to_label)
                && (r.q.requester.as_str(), r.q.to_room.as_str()) == (n.requester, n.to_room)
        });
        if let Some(r) = same {
            return Some(r.q.id);
        }
        if let Some((mine, total)) = cap {
            if self.waiting_of(n.requester) >= mine || self.crossings_waiting() >= total {
                return None;
            }
        }
        let id = self.rows.len() as i64 + 1;
        let q = QueuedReview {
            id,
            seq: n.seq,
            to_label: n.to_label.into(),
            reason: n.reason.into(),
            ts: now,
            to_room: n.to_room.into(),
            requester: n.requester.into(),
            ..QueuedReview::pointer(n.room, n.seq)
        };
        self.rows.push(Row {
            q,
            resolved: false,
            told: 0,
        });
        Some(id)
    }

    fn row(&mut self, id: i64) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.q.id == id)
    }

    fn resolve(&mut self, res: &ReviewResolution) -> bool {
        let Some(row) = self.row(res.id).filter(|r| r.waits()) else {
            return false;
        };
        row.resolved = true;
        row.q.verdict = res.verdict.into();
        row.q.detail = res.detail.into();
        row.q.redacted = res.redacted.into();
        true
    }

    fn flag(&mut self, id: i64, note: &str) {
        if let Some(row) = self.row(id).filter(|r| r.waits()) {
            row.q.detail = note.into();
        }
    }

    fn apply(&mut self, id: i64, outcome: &str) {
        if let Some(row) = self.row(id) {
            row.q.applied = outcome.into();
        }
    }

    fn waiting_of(&self, requester: &str) -> usize {
        let of = |r: &&Row| r.waits() && r.crossing() && r.q.requester == requester;
        self.rows.iter().filter(of).count()
    }

    fn crossings_waiting(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.waits() && r.crossing())
            .count()
    }

    /// The first `limit` rows `keep` accepts, oldest first.
    fn page(&self, limit: usize, keep: impl Fn(&Row) -> bool) -> Vec<QueuedReview> {
        let kept = self.rows.iter().filter(|r| keep(r)).take(limit);
        kept.map(|r| r.q.clone()).collect()
    }

    fn newest(&self, limit: usize) -> Vec<QueuedReview> {
        let kept = self.rows.iter().rev().take(limit);
        kept.map(|r| r.q.clone()).collect()
    }

    fn unapplied(&self, limit: usize) -> Vec<QueuedReview> {
        self.page(limit, |r| {
            r.crossing()
                && matches!(r.q.verdict.as_str(), "allow" | "redact")
                && r.q.applied.is_empty()
        })
    }

    /// The news of `member`'s crossings from `room`, marked as told.
    fn notices(&mut self, room: &str, member: &str) -> Vec<QueuedReview> {
        let mut out = Vec::new();
        for r in &mut self.rows {
            if r.q.room != room || r.q.requester != member || !r.crossing() {
                continue;
            }
            let stage = if r.q.verdict == "deny" || !r.q.applied.is_empty() {
                2
            } else {
                1
            };
            if stage > r.told {
                r.told = stage;
                out.push(r.q.clone());
            }
        }
        out
    }
}

/// The store and the reference, taken through the same drawn operations.
struct Both<'a> {
    tc: &'a hegel::TestCase,
    s: SqliteStore,
    want: Reference,
}

impl Both<'_> {
    fn pick(&self, n: u8) -> u8 {
        use hegel::generators as gs;
        self.tc.draw(gs::integers::<u8>().max_value(n - 1))
    }

    fn of<'w>(&self, words: &[&'w str]) -> &'w str {
        words[self.pick(words.len() as u8) as usize]
    }

    fn id(&self) -> i64 {
        1 + i64::from(self.pick(8))
    }

    fn step(&mut self, now: i64) {
        match self.pick(8) {
            0..=2 => self.enqueue(now),
            3 => self.resolve(now),
            4 => {
                let (id, note) = (self.id(), self.of(&["", "held", "asked"]));
                self.s.set_review_flag(id, note).unwrap();
                self.want.flag(id, note);
            }
            5 => {
                let (id, outcome) = (self.id(), self.of(&["released", "blocked"]));
                self.s.mark_review_applied(id, outcome).unwrap();
                self.want.apply(id, outcome);
            }
            _ => {
                let (room, who) = (self.of(&ROOMS), self.of(&WHO));
                let got = self.s.crossing_notices(room, who).unwrap();
                assert_eq!(
                    got,
                    self.want.notices(room, who),
                    "notices of {who} in {room}"
                );
            }
        }
    }

    fn enqueue(&mut self, now: i64) {
        let (room, seq) = (self.of(&ROOMS), 1 + i64::from(self.pick(2)));
        let mut item = NewReview::new(room, seq, self.of(&LABELS), "crosses");
        if self.pick(4) > 0 {
            item = item.crossing(self.of(&TARGETS), self.of(&WHO));
        }
        if self.pick(2) == 0 {
            let got = self.s.enqueue_review(&item, now).unwrap();
            assert_eq!(Some(got), self.want.enqueue(&item, now, None), "enqueue");
        } else {
            let cap = (1 + usize::from(self.pick(3)), 1 + usize::from(self.pick(5)));
            let got = self.s.enqueue_review_capped(&item, now, cap.0, cap.1);
            let want = self.want.enqueue(&item, now, Some(cap));
            assert_eq!(got.unwrap(), want, "capped enqueue {cap:?}");
        }
    }

    fn resolve(&mut self, now: i64) {
        let (id, verdict) = (self.id(), self.of(&["allow", "redact", "deny"]));
        let res = ReviewResolution::new(id, verdict, self.of(&["", "why"]));
        let res = res.redacting(if verdict == "redact" { "shown" } else { "" });
        let got = self.s.resolve_review(&res, now).unwrap();
        assert_eq!(got, self.want.resolve(&res), "resolve {id}");
    }

    /// Every read that changes nothing, at a page size small enough to cut the queue short.
    fn reads(&self) {
        let limit = 1 + usize::from(self.pick(6));
        let after = i64::from(self.pick(8));
        let (s, want) = (&self.s, &self.want);
        let pending = want.page(limit, Row::waits);
        assert_eq!(
            s.pending_reviews(limit).unwrap(),
            pending,
            "pending {limit}"
        );
        let later = want.page(limit, |r| r.waits() && r.q.id > after);
        let got = s.pending_reviews_after(after, limit).unwrap();
        assert_eq!(got, later, "pending after {after}, {limit}");
        assert_eq!(s.reviews(limit).unwrap(), want.newest(limit), "all {limit}");
        let due = want.unapplied(limit);
        assert_eq!(
            s.unapplied_reviews(limit).unwrap(),
            due,
            "unapplied {limit}"
        );
        for who in WHO {
            let got = s.waiting_crossings_of(who).unwrap();
            assert_eq!(got, want.waiting_of(who), "waiting of {who}");
        }
    }
}

/// After any mix of enqueues (capped or not), verdicts, flags, applications and notices, every answer of the queue is
/// the reference's.
#[hegel::test]
fn the_queue_answers_as_a_plain_list_would_after_any_sequence_of_operations(tc: hegel::TestCase) {
    use hegel::generators as gs;
    let mut both = Both {
        tc: &tc,
        s: store(),
        want: Reference::default(),
    };
    for step in 0..tc.draw(gs::integers::<u8>().max_value(30)) {
        both.step(10 + i64::from(step));
        both.reads();
    }
}

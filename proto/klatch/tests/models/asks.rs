//! The ask lifecycle against a reference machine (#3236). The rules it holds the gateway to are the ones klatch
//! has: an ask is open or ended; another member's answer or a counting close ends it (the asker's close, or for a
//! `review:` ask another member's); only the asker's later `reopen` opens it again; a word posted before the ask's
//! number exists counts for nothing. One member at a time holds `ask:<N>`. A ring of waits is reported, not refused,
//! with the first name yielding; a helper is told its asker is gone when it said `done` before an answer or has not
//! been seen.

use crate::{MEMBERS, ROOM, gateway, member_index, principal};
use hegel::TestCase;
use hegel::generators as gs;
use klatch::domain::{
    Error, MEMBER_ACTIVE_SECS, OutcomeKind, ask_cycles, gone_asker_notes, served_by,
};
use klatch::gateway::{ClaimSpec, Gateway, HistoryRange};
use klatch::store::SqliteStore;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// Clock steps on both sides of an ask claim's lease (90s) and of the time a silent member counts as gone.
const STEPS: [i64; 4] = [1, 89, 90, MEMBER_ACTIVE_SECS];

#[derive(Clone, Debug)]
struct Ask {
    asker: usize,
    review: bool,
    open: bool,
    /// Declines and failures, in order: what and by whom.
    outcomes: Vec<(OutcomeKind, usize)>,
    /// Who asked for more and has had no `info` from the asker.
    waiting: Option<usize>,
}

struct AskRoom {
    gw: Gateway<SqliteStore>,
    now: Arc<AtomicI64>,
    asks: BTreeMap<i64, Ask>,
    /// The number of the newest message, so a word can name one that is not posted yet.
    last: i64,
    posts: usize,
    /// Every answer posted: who, and the number it named, kept only when that ask already existed.
    answered: BTreeSet<(usize, i64)>,
}

impl AskRoom {
    fn new() -> Self {
        let (gw, now) = gateway();
        Self {
            gw,
            now,
            asks: BTreeMap::new(),
            last: 0,
            posts: 0,
            answered: BTreeSet::new(),
        }
    }

    /// Posts `body` with a count after it, since klatch refuses the same words twice in a row.
    fn post(&mut self, tc: &TestCase, who: usize, body: &str) -> i64 {
        self.posts += 1;
        let body = &format!("{body} ({})", self.posts);
        tc.note(&format!("{}: {body}", MEMBERS[who]));
        let posted = self.gw.post(&principal(who as u8), ROOM, body).unwrap();
        self.last = posted.seq;
        posted.seq
    }

    /// The number of a posted ask, or one a few past the newest message.
    fn number(&self, tc: &TestCase) -> i64 {
        let known: Vec<i64> = self.asks.keys().copied().collect();
        let at = tc.draw(gs::integers::<usize>().max_value(known.len() + 1));
        known
            .get(at)
            .copied()
            .unwrap_or_else(|| self.last + 1 + (at - known.len()) as i64)
    }

    /// Who holds `ask:<n>`, from the gateway's listing of live claims.
    fn holders(&self) -> Vec<(i64, String)> {
        self.gw
            .claims(&principal(0), ROOM)
            .unwrap()
            .into_iter()
            .filter_map(|c| Some((c.path.strip_prefix("ask:")?.parse().ok()?, c.owner)))
            .collect()
    }
}

fn who(tc: &TestCase) -> usize {
    tc.draw(member_index()) as usize
}

#[hegel::state_machine]
impl AskRoom {
    #[rule]
    fn ask(&mut self, tc: TestCase) {
        let asker = who(&tc);
        let review = tc.draw(gs::booleans());
        let class = if review { "review" } else { "decision" };
        let body = format!("seeking: {class}: q");
        let seq = self.post(&tc, asker, &body);
        let open = Ask {
            asker,
            review,
            open: true,
            outcomes: Vec::new(),
            waiting: None,
        };
        self.asks.insert(seq, open);
    }

    #[rule]
    fn answer(&mut self, tc: TestCase) {
        let (me, n) = (who(&tc), self.number(&tc));
        self.post(&tc, me, &format!("answer to #{n}: yes"));
        if let Some(a) = self.asks.get_mut(&n) {
            self.answered.insert((me, n));
            if a.asker != me {
                a.open = false;
            }
        }
    }

    #[rule]
    fn close(&mut self, tc: TestCase) {
        let (me, n) = (who(&tc), self.number(&tc));
        let word = ["", " ok", " unresolved"][tc.draw(gs::integers::<usize>().max_value(2))];
        self.post(&tc, me, &format!("closed #{n}{word}"));
        if let Some(a) = self.asks.get_mut(&n)
            && (a.asker == me) != a.review
        {
            a.open = false;
        }
    }

    #[rule]
    fn reopen(&mut self, tc: TestCase) {
        let (me, n) = (who(&tc), self.number(&tc));
        self.post(&tc, me, &format!("reopen #{n}: not yet"));
        if let Some(a) = self.asks.get_mut(&n)
            && a.asker == me
        {
            a.open = true;
        }
    }

    #[rule]
    fn decline_or_fail(&mut self, tc: TestCase) {
        let (me, n) = (who(&tc), self.number(&tc));
        let (kind, body) = match tc.draw(gs::integers::<u8>().max_value(3)) {
            0 => (OutcomeKind::Busy, format!("declined #{n} busy: later")),
            1 => (OutcomeKind::Cannot, format!("declined #{n} cannot: no")),
            2 => (OutcomeKind::Failed, format!("failed #{n}: broke")),
            _ => (OutcomeKind::Partial, format!("partial #{n}: half")),
        };
        self.post(&tc, me, &body);
        if let Some(a) = self.asks.get_mut(&n)
            && a.asker != me
        {
            a.outcomes.push((kind, me));
        }
    }

    #[rule]
    fn clarify(&mut self, tc: TestCase) {
        let (me, n) = (who(&tc), self.number(&tc));
        let need = tc.draw(gs::booleans());
        let word = if need { "need-info" } else { "info" };
        self.post(&tc, me, &format!("{word} #{n}: x"));
        if let Some(a) = self.asks.get_mut(&n) {
            if need && a.asker != me {
                a.waiting = Some(me);
            } else if !need && a.asker == me {
                a.waiting = None;
            }
        }
    }

    #[rule]
    fn claim(&mut self, tc: TestCase) {
        let (me, n) = (who(&tc), self.number(&tc));
        tc.note(&format!("{} claims ask:{n}", MEMBERS[me]));
        let held = self.holders().into_iter().find(|(ask, _)| *ask == n);
        let path = format!("ask:{n}");
        let spec = ClaimSpec::new(&path, 90, "model");
        match self.gw.claim(&principal(me as u8), ROOM, &spec) {
            Ok(()) => assert!(
                held.as_ref().is_none_or(|(_, by)| by == MEMBERS[me]),
                "ask:{n} granted over {held:?}"
            ),
            Err(Error::Conflict { owner, .. }) => assert_eq!(
                held.map(|(_, by)| by),
                Some(owner),
                "conflict with no holder"
            ),
            Err(other) => panic!("unexpected error {other:?}"),
        }
    }

    #[rule]
    fn release(&mut self, tc: TestCase) {
        let (me, n) = (who(&tc), self.number(&tc));
        tc.note(&format!("{} releases ask:{n}", MEMBERS[me]));
        let holds = self.holders().contains(&(n, MEMBERS[me].to_string()));
        match self
            .gw
            .release(&principal(me as u8), ROOM, &format!("ask:{n}"))
        {
            Ok(()) => {}
            Err(Error::NotFound(_)) => assert!(!holds, "refused to release a held ask:{n}"),
            Err(other) => panic!("unexpected error {other:?}"),
        }
    }

    #[rule]
    fn done(&mut self, tc: TestCase) {
        let me = who(&tc);
        tc.note(&format!("{} is done", MEMBERS[me]));
        self.gw
            .set_status(&principal(me as u8), ROOM, "done")
            .unwrap();
    }

    #[rule]
    fn time_passes(&mut self, tc: TestCase) {
        let by = STEPS[tc.draw(gs::integers::<usize>().max_value(STEPS.len() - 1))];
        tc.note(&format!("{by}s pass"));
        self.now.fetch_add(by, Ordering::SeqCst);
    }

    #[invariant]
    fn the_open_asks_are_exactly_the_model_s(&mut self, _: TestCase) {
        let holders = self.holders();
        let listed = self.gw.open_asks(&principal(0), ROOM).unwrap();
        let got: Vec<_> = listed
            .iter()
            .map(|a| {
                let outcomes: Vec<_> = a.outcomes.iter().map(|o| (o.kind, o.by.clone())).collect();
                let waiting = a.waiting_on_asker.as_ref().map(|w| w.by.clone());
                (a.seq, a.sender.clone(), a.claimed, outcomes, waiting)
            })
            .collect();
        let name = |i: usize| MEMBERS[i].to_string();
        let want: Vec<_> = self
            .asks
            .iter()
            .filter(|(_, a)| a.open)
            .map(|(seq, a)| {
                let claimed = holders.iter().any(|(n, _)| n == seq);
                let outcomes: Vec<_> = a.outcomes.iter().map(|(k, by)| (*k, name(*by))).collect();
                (*seq, name(a.asker), claimed, outcomes, a.waiting.map(name))
            })
            .collect();
        assert_eq!(got, want, "the open asks differ from the model");
    }

    /// Every ring of waits is found once, from its first name; nothing else is called a ring.
    #[invariant]
    fn the_rings_of_waits_are_exactly_the_model_s(&mut self, _: TestCase) {
        let now = self.now.load(Ordering::SeqCst);
        let listed = self.gw.open_asks(&principal(0), ROOM).unwrap();
        let claims = self.gw.claims(&principal(0), ROOM).unwrap();
        let waits: BTreeSet<(&str, &str)> = self
            .holders()
            .iter()
            .filter_map(|(n, by)| {
                let a = self.asks.get(n).filter(|a| a.open)?;
                let holder = MEMBERS.iter().find(|m| **m == by.as_str())?;
                (MEMBERS[a.asker] != *holder).then_some((MEMBERS[a.asker], *holder))
            })
            .collect();
        // three members: a ring is a pair waiting on each other, or all three in one of the two directions
        let [a, b, c] = MEMBERS;
        let want: BTreeSet<Vec<&str>> = [
            vec![a, b],
            vec![a, c],
            vec![b, c],
            vec![a, b, c],
            vec![a, c, b],
        ]
        .into_iter()
        .filter(|ring| {
            (0..ring.len()).all(|i| waits.contains(&(ring[i], ring[(i + 1) % ring.len()])))
        })
        .collect();
        let got: Vec<Vec<String>> = ask_cycles(&listed, &claims, now)
            .iter()
            .map(|c| c.steps.iter().map(|s| s.waiter.clone()).collect())
            .collect();
        let unique: BTreeSet<Vec<&str>> = got
            .iter()
            .map(|ring| ring.iter().map(String::as_str).collect())
            .collect();
        assert_eq!(unique.len(), got.len(), "a ring is named twice: {got:?}");
        assert_eq!(unique, want, "the rings differ for the waits {waits:?}");
    }

    #[invariant]
    fn a_helper_is_told_of_exactly_the_askers_that_are_gone(&mut self, _: TestCase) {
        let now = self.now.load(Ordering::SeqCst);
        let all = HistoryRange {
            since: Some(0),
            last: Some(200),
        };
        let messages = self.gw.history(&principal(0), ROOM, all).unwrap().messages;
        let listed = self.gw.open_asks(&principal(0), ROOM).unwrap();
        let claims = self.gw.claims(&principal(0), ROOM).unwrap();
        let members = self.gw.who(&principal(0), ROOM).unwrap();
        let holders = self.holders();
        for (helper, me) in MEMBERS.iter().enumerate() {
            let served = served_by(&messages, (&listed, &claims), (me, now));
            let notes = gone_asker_notes(&served, &members, &[], now);
            for (asker, name) in MEMBERS.iter().enumerate() {
                let Some(m) = members.iter().find(|m| m.name == *name) else {
                    panic!("{name} left the room");
                };
                let done = m.status.as_deref() == Some("done");
                let quiet = now - m.last_seen >= MEMBER_ACTIVE_SECS;
                let gone = asker != helper
                    && self
                        .asks
                        .iter()
                        .filter(|(_, a)| a.asker == asker)
                        .any(|(n, a)| {
                            let answered = self.answered.contains(&(helper, *n));
                            let held = a.open && holders.contains(&(*n, me.to_string()));
                            // `done` after an answer is the clean end
                            (answered && !done && quiet) || (!answered && held && (done || quiet))
                        });
                let told = notes
                    .iter()
                    .any(|t| t.starts_with(&format!("klatch wait: {name} ")));
                assert_eq!(told, gone, "{me} about {name}: {notes:?}");
            }
        }
    }
}

#[hegel::test]
fn asks_agree_with_the_model_under_any_sequence_of_words_claims_and_time(tc: TestCase) {
    hegel::stateful::machine(AskRoom::new()).run(tc);
}

//! What the reads cost as closed asks accumulate (#2973), with no other load. One room is filled with asks that are each
//! answered, one ask stays open (several reads only look at old asks while one is), and at each step a viewer's `asks`,
//! `board`, session digest, tool-call hook with nothing new and tool-call hook with one new message are timed (median of
//! five). By default it is small; a measurement run sets `KLATCH_SCALE_ASKS` (at most 20000).

use super::scale_members::percentile;
use super::scale_sustained::bounded;
use super::*;

pub(super) fn all() -> Vec<Scenario> {
    vec![Scenario {
        name: "reads_as_closed_asks_accumulate",
        origin: "#2973",
        layer: "scale",
        run: closed_asks,
    }]
}

/// The most closed asks of one run, and the members that ask and answer them in turn (a member may post 100 messages a
/// minute in a room).
const MAX_ASKS: u64 = 20_000;
const SEEDERS: usize = 100;

/// The numbers of closed asks at which the reads are timed: none, a tenth, a quarter, half and all.
fn rungs(all: usize) -> Vec<usize> {
    let mut at = vec![0, all / 10, all / 4, all / 2, all];
    at.dedup();
    at
}

/// The median time of five runs of one read by the viewer, and the size of its last output. `before` runs first each
/// time.
fn timed(
    w: &World,
    args: &[&str],
    before: impl Fn() -> Result<(), String>,
) -> Result<(f64, f64), String> {
    let (mut times, mut bytes) = (Vec::new(), 0);
    for _ in 0..5 {
        before()?;
        let t = Instant::now();
        let out = w.ok("viewer", args)?;
        times.push(ms(t));
        bytes = out.len();
        check(
            !out.contains("[klatch] could not "),
            format!("{args:?} failed: {out}"),
        )?;
    }
    Ok((percentile(&times, 0.5), bytes as f64))
}

/// Ask and answer until `to` asks are closed, from `from`.
fn close_asks(w: &World, from: usize, to: usize) -> Result<(), String> {
    for i in from..to {
        let asker = format!("seeder{}", i % SEEDERS);
        let said = w.ok(&asker, &["ask", "room0", &format!("who knows thing {i}")])?;
        let number = said
            .strip_prefix("asked #")
            .and_then(|s| s.split(' ').next())
            .ok_or_else(|| format!("no ask number in {said:?}"))?;
        let answerer = format!("seeder{}", (i + 1) % SEEDERS);
        w.ok(
            &answerer,
            &["answer", "room0", number, &format!("thing {i} is here")],
        )?;
    }
    Ok(())
}

fn closed_asks(w: &World) -> Res {
    let all = bounded(
        std::env::var("KLATCH_SCALE_ASKS").ok().as_deref(),
        40,
        MAX_ASKS,
    ) as usize;
    w.ok("viewer", &["join", "room0"])?;
    for i in 0..SEEDERS {
        w.ok(&format!("seeder{i}"), &["join", "room0"])?;
    }
    w.ok("seeder0", &["ask", "room0", "the one that stays open"])?;
    let mut metrics: Metrics = vec![("asks".into(), all as f64)];
    let mut closed = 0;
    let nothing = || Ok(());
    let hook = ["hook", "--event", "PostToolUse", "--machine-status"];
    for rung in rungs(all) {
        close_asks(w, closed, rung)?;
        closed = rung;
        // the viewer catches up, so that the timed hooks show no backlog
        w.ok("viewer", &["read", "room0"])?;
        w.ok("viewer", &hook)?;
        // the same text twice in a row is refused, so each one is numbered
        let said = std::cell::Cell::new(0);
        let news = || {
            said.set(said.get() + 1);
            let text = format!("new message {} after {rung} asks", said.get());
            w.ok("seeder1", &["post", "room0", &text]).map(|_| ())
        };
        let reads = [
            ("asks", timed(w, &["asks", "room0"], nothing)?),
            ("board", timed(w, &["board", "room0"], nothing)?),
            ("idle_hook", timed(w, &hook, nothing)?),
            ("news_hook", timed(w, &hook, news)?),
            (
                "digest",
                timed(w, &["hook", "--event", "SessionStart"], nothing)?,
            ),
        ];
        if let Ok(out) = std::env::var("TMP_TRACE_OUT") {
            let f = format!("{out}.{closed}");
            let t = Instant::now();
            w.run_env("viewer", &hook, &[("KLATCH_SQLTRACE", &f)]);
            eprintln!("traced hook closed={closed} ms={:.1}", ms(t));
        }
        let mut line = format!("closed_asks closed={closed}");
        for (name, (time, bytes)) in reads {
            line.push_str(&format!(" {name}_ms={time:.1} {name}_bytes={bytes}"));
            metrics.push((format!("{name}_{closed}_ms"), time));
        }
        let size = |name| std::fs::metadata(w.home.join(name)).map_or(0, |m| m.len());
        eprintln!(
            "{line} db_bytes={} wal_bytes={}",
            size("rooms.db"),
            size("rooms.db-wal")
        );
    }
    check(
        w.ok("viewer", &["asks", "room0"])?
            .contains("the one that stays open"),
        "the open ask is still listed",
    )?;
    Ok(metrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rungs_start_at_none_end_at_all_and_never_repeat() {
        assert_eq!(rungs(5000), [0, 500, 1250, 2500, 5000]);
        assert_eq!(rungs(2), [0, 1, 2]);
    }

    #[test]
    fn the_scenario_is_registered_in_the_scale_layer() {
        let s = crate::scenarios::all()
            .into_iter()
            .find(|s| s.name == "reads_as_closed_asks_accumulate")
            .expect("registered");
        assert_eq!((s.layer, s.origin), ("scale", "#2973"));
    }
}

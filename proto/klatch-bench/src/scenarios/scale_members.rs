//! Many members and concurrent hooks (#2768). The other scale scenarios grow the store (#262); this one grows the number of
//! members that act at once. It is light by default (it runs in the nightly gate and on path-filtered pull requests): one
//! room, 100 distinct members (`KLATCH_SCALE_MEMBERS`, at most 1000), 3 rounds (`KLATCH_SCALE_ROUNDS`, at most 20) in
//! which every member fires a `PostToolUse` hook with machine status
//! at the same moment. It asserts that no hook fails, that none exits with 5 (the store's lock timeout), and then times the
//! reads that grow with the member count (`who`, `board`, the session digest). The timings are informational, like the
//! scale budget. Traffic kept up over time is `scale_sustained`; what was measured is in the design item.

use super::scale_sustained::bounded;
use super::*;

pub(super) fn all() -> Vec<Scenario> {
    vec![Scenario {
        name: "many_members_fire_hooks_together",
        origin: "#2768",
        layer: "scale",
        run: members_fire_hooks,
    }]
}

/// The `p` quantile (0.0 to 1.0) of the samples, nearest rank; 0 for no samples.
pub(super) fn percentile(samples: &[f64], p: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn members_fire_hooks(w: &World) -> Res {
    let env =
        |name, default, max| bounded(std::env::var(name).ok().as_deref(), default, max) as usize;
    let members = env("KLATCH_SCALE_MEMBERS", 100, 1000);
    let rounds = env("KLATCH_SCALE_ROUNDS", 3, 20);
    let names: Vec<String> = (0..members).map(|i| format!("agent{i}")).collect();
    for n in &names {
        w.ok(n, &["join", "lobby"])?;
    }
    w.ok("poster", &["post", "lobby", "everyone is here"])?;
    let mut hook_ms = Vec::new();
    let mut round_ms: f64 = 0.0;
    for _ in 0..rounds {
        let start = Instant::now();
        let children: Vec<_> = names
            .iter()
            .map(|n| {
                w.spawn(n, &["hook", "--event", "PostToolUse", "--machine-status"])
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<_, _>>()?;
        let mut failed = Vec::new();
        for c in children {
            let o = c.wait_with_output().map_err(|e| e.to_string())?;
            hook_ms.push(ms(start));
            match o.status.code() {
                Some(0) => {}
                Some(5) => failed.push("exit 5 (lock timeout)".to_string()),
                other => failed.push(format!(
                    "exit {other:?}: {}",
                    String::from_utf8_lossy(&o.stderr).trim()
                )),
            }
        }
        check(
            failed.is_empty(),
            format!(
                "{} of {members} hooks failed in a round: {:?}",
                failed.len(),
                &failed[..failed.len().min(3)]
            ),
        )?;
        round_ms = round_ms.max(ms(start));
    }
    let t = Instant::now();
    let who = w.ok("viewer", &["who", "lobby"])?;
    let who_ms = ms(t);
    let t = Instant::now();
    let board = w.ok("viewer", &["board", "lobby"])?;
    let board_ms = ms(t);
    let t = Instant::now();
    let digest = w.ok("agent0", &["hook"])?;
    let digest_ms = ms(t);
    check(
        who.contains("agent99"),
        "who lists every one of the members",
    )?;
    Ok(vec![
        ("members".into(), members as f64),
        ("rounds".into(), rounds as f64),
        ("hooks".into(), hook_ms.len() as f64),
        ("round_ms".into(), round_ms),
        ("hook_p50_ms".into(), percentile(&hook_ms, 0.5)),
        ("hook_p95_ms".into(), percentile(&hook_ms, 0.95)),
        ("who_ms".into(), who_ms),
        ("board_ms".into(), board_ms),
        ("digest_ms".into(), digest_ms),
        ("who_bytes".into(), who.len() as f64),
        ("board_bytes".into(), board.len() as f64),
        ("digest_bytes".into(), digest.len() as f64),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentile_is_the_nearest_rank_of_the_sorted_samples() {
        let s = [5.0, 1.0, 3.0, 2.0, 4.0];
        assert_eq!(percentile(&s, 0.5), 3.0);
        assert_eq!(percentile(&s, 0.95), 5.0);
        assert_eq!(percentile(&s, 0.0), 1.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn the_scenario_is_registered_in_the_scale_layer() {
        let all = crate::scenarios::all();
        let s = all
            .iter()
            .find(|s| s.name == "many_members_fire_hooks_together")
            .expect("registered");
        assert_eq!((s.layer, s.origin), ("scale", "#2768"));
    }
}

//! `klatch stats --check` (#3068): reads each room as its member and prints the findings of `domain/stats_check.rs`.
//! Exit 0 with none, 1 with any, 2 when a room or the rules file could not be read: a failed check is never clean.

use super::*;
use klatch::domain::{CheckRoom, CheckRules, check_room, shown_path};
use klatch::gateway::HistoryRange;
use std::path::PathBuf;

/// How far back a room is read for posts, answers and mentions.
const LOOK_BACK: usize = 200;

pub(super) fn run(ctx: &Ctx, room: Option<String>, rules: Option<PathBuf>) {
    match findings(ctx, room, rules) {
        Ok(found) if found.is_empty() => {}
        Ok(found) => {
            for line in found {
                println!("{line}");
            }
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(2);
        }
    }
}

fn findings(ctx: &Ctx, room: Option<String>, rules: Option<PathBuf>) -> Result<Vec<String>> {
    let rules = match rules {
        Some(path) => {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read {}", shown_path(&path)))?;
            CheckRules::parse(&text).map_err(anyhow::Error::msg)?
        }
        None => CheckRules::default(),
    };
    eprintln!("klatch: checking with {}", rules.to_line());
    let rooms = match room {
        Some(room) => vec![room],
        None => ctx.t.rooms()?,
    };
    let mut found = Vec::new();
    for room in rooms {
        let stats = ctx.t.room_stats(&room)?;
        let board = ctx.t.board(&room)?;
        let range = HistoryRange {
            last: Some(LOOK_BACK),
            ..HistoryRange::default()
        };
        let seen = CheckRoom {
            room: &room,
            asks: &board.asks,
            goals: &board.goals,
            goal_times: &board.goal_times,
            claims: &ctx.t.claims(&room)?,
            members: &ctx.t.who(&room)?,
            history: &ctx.t.history(&room, range)?.messages,
            messages: stats.messages,
            status_messages: stats.status_messages,
            pr_cap: stats.pr_cap,
        };
        found.extend(check_room(&seen, &rules, ctx.now));
    }
    Ok(found)
}

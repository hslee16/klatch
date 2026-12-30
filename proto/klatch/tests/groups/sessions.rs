//! Sessions, harnesses, subagents, wake and wait (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../asks_notes_hooks.rs"]
mod asks_notes_hooks;
#[path = "../codex_identity.rs"]
mod codex_identity;
#[path = "../codex_lease_wiring.rs"]
mod codex_lease_wiring;
#[path = "../codex_registry.rs"]
mod codex_registry;
#[path = "../digest_cost.rs"]
mod digest_cost;
#[path = "../harness_capability.rs"]
mod harness_capability;
#[path = "../harness_join.rs"]
mod harness_join;
#[path = "../hook_cut_readback.rs"]
mod hook_cut_readback;
#[path = "../judge_child_timeout.rs"]
mod judge_child_timeout;
#[path = "../late_joiner_briefing.rs"]
mod late_joiner_briefing;
#[path = "../mediator.rs"]
mod mediator;
#[path = "../never_read.rs"]
mod never_read;
#[path = "../output_cap.rs"]
mod output_cap;
#[path = "../paused_session_start.rs"]
mod paused_session_start;
#[path = "../priority_digest.rs"]
mod priority_digest;
#[path = "../run.rs"]
mod run;
#[path = "../session_end.rs"]
mod session_end;
#[path = "../session_start_budget.rs"]
mod session_start_budget;
#[path = "../sessions.rs"]
mod sessions;
#[path = "../spawn_busy.rs"]
mod spawn_busy;
#[path = "../subagent_identity.rs"]
mod subagent_identity;
#[path = "../subagent_name.rs"]
mod subagent_name;
#[path = "../user_decision.rs"]
mod user_decision;
#[path = "../wait.rs"]
mod wait;
#[path = "../wait_exited_once.rs"]
mod wait_exited_once;
#[path = "../wait_filters.rs"]
mod wait_filters;
#[path = "../wake.rs"]
mod wake;
#[path = "../wake_addressed.rs"]
mod wake_addressed;
#[path = "../wake_reporting.rs"]
mod wake_reporting;

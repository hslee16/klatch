//! Callers, names, seats and scopes (the gate runs this group with a bogus inherited bundle) (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../anchor.rs"]
mod anchor;
#[path = "../asks_json.rs"]
mod asks_json;
#[path = "../board.rs"]
mod board;
#[path = "../caller.rs"]
mod caller;
#[path = "../claim_target.rs"]
mod claim_target;
#[path = "../claims_mine.rs"]
mod claims_mine;
#[path = "../clarify.rs"]
mod clarify;
#[path = "../could_answer.rs"]
mod could_answer;
#[path = "../fact_post.rs"]
mod fact_post;
#[path = "../facts_first_cli.rs"]
mod facts_first_cli;
#[path = "../goal_record.rs"]
mod goal_record;
#[path = "../history_json.rs"]
mod history_json;
#[path = "../identity_hints.rs"]
mod identity_hints;
#[path = "../invite.rs"]
mod invite;
#[path = "../json_output.rs"]
mod json_output;
#[path = "../lobby.rs"]
mod lobby;
#[path = "../member_kind.rs"]
mod member_kind;
#[path = "../pr_cap_cli.rs"]
mod pr_cap_cli;
#[path = "../read_json.rs"]
mod read_json;
#[path = "../room_lease_grace_cli.rs"]
mod room_lease_grace_cli;
#[path = "../scope_mismatch.rs"]
mod scope_mismatch;
#[path = "../scopes.rs"]
mod scopes;
#[path = "../seat_display.rs"]
mod seat_display;
#[path = "../seat_dynamic.rs"]
mod seat_dynamic;
#[path = "../seat_launch_name.rs"]
mod seat_launch_name;
#[path = "../seat_model.rs"]
mod seat_model;
#[path = "../seat_numbered.rs"]
mod seat_numbered;
#[path = "../self_stats.rs"]
mod self_stats;
#[path = "../session_bind.rs"]
mod session_bind;
#[path = "../session_events.rs"]
mod session_events;
#[path = "../split_by_release.rs"]
mod split_by_release;
#[path = "../typed_name_shadow.rs"]
mod typed_name_shadow;
#[path = "../wait_json.rs"]
mod wait_json;
#[path = "../who_json.rs"]
mod who_json;
#[path = "../worker_declared_harness.rs"]
mod worker_declared_harness;
#[path = "../worker_stats_scope.rs"]
mod worker_stats_scope;

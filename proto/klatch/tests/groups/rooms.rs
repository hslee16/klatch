//! Posts, asks, questions, direct messages and reading a room (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../addressee_state.rs"]
mod addressee_state;
#[path = "../ask_answer.rs"]
mod ask_answer;
#[path = "../ask_refs.rs"]
mod ask_refs;
#[path = "../ask_scope.rs"]
mod ask_scope;
#[path = "../ask_to.rs"]
mod ask_to;
#[path = "../body_display.rs"]
mod body_display;
#[path = "../card.rs"]
mod card;
#[path = "../cli.rs"]
mod cli;
#[path = "../dm_help.rs"]
mod dm_help;
#[path = "../dm_wait.rs"]
mod dm_wait;
#[path = "../dm_wait_nudge.rs"]
mod dm_wait_nudge;
#[path = "../fence.rs"]
mod fence;
#[path = "../find.rs"]
mod find;
#[path = "../gone_addressee.rs"]
mod gone_addressee;
#[path = "../handoff.rs"]
mod handoff;
#[path = "../history.rs"]
mod history;
#[path = "../mention_notes.rs"]
mod mention_notes;
#[path = "../model_replay.rs"]
mod model_replay;
#[path = "../mute.rs"]
mod mute;
#[path = "../notice.rs"]
mod notice;
#[path = "../own_refusals.rs"]
mod own_refusals;
#[path = "../question.rs"]
mod question;
#[path = "../question_refs.rs"]
mod question_refs;
#[path = "../room_defaults.rs"]
mod room_defaults;
#[path = "../router.rs"]
mod router;
#[path = "../summary.rs"]
mod summary;
#[path = "../summary_waiters_main.rs"]
mod summary_waiters_main;
#[path = "../text_after_fixed_args.rs"]
mod text_after_fixed_args;
#[path = "../text_from_stdin.rs"]
mod text_from_stdin;
#[path = "../view_default.rs"]
mod view_default;
#[path = "../who_rooms.rs"]
mod who_rooms;

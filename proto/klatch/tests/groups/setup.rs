//! `klatch init`, consent, hooks and settings files (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../auto_checkpoint.rs"]
mod auto_checkpoint;
#[path = "../consent.rs"]
mod consent;
#[path = "../convention_cost.rs"]
mod convention_cost;
#[path = "../hook_failure.rs"]
mod hook_failure;
#[path = "../hook_hermes.rs"]
mod hook_hermes;
#[path = "../hook_identity.rs"]
mod hook_identity;
#[path = "../hook_input.rs"]
mod hook_input;
#[path = "../hook_no_store.rs"]
mod hook_no_store;
#[path = "../hook_output.rs"]
mod hook_output;
#[path = "../hook_record_only.rs"]
mod hook_record_only;
#[path = "../init.rs"]
mod init;
#[path = "../init_checkpoint.rs"]
mod init_checkpoint;
#[path = "../init_codex.rs"]
mod init_codex;
#[path = "../init_ensure_receivers.rs"]
mod init_ensure_receivers;
#[path = "../init_machine_status.rs"]
mod init_machine_status;
#[path = "../init_mode.rs"]
mod init_mode;
#[path = "../init_passive_claims.rs"]
mod init_passive_claims;
#[path = "../init_pi_omp.rs"]
mod init_pi_omp;
#[path = "../init_pre_edit.rs"]
mod init_pre_edit;
#[path = "../init_reply_note.rs"]
mod init_reply_note;
#[path = "../init_stop_mail.rs"]
mod init_stop_mail;
#[path = "../init_stop_warn.rs"]
mod init_stop_warn;
#[path = "../init_wake_retired.rs"]
mod init_wake_retired;
#[path = "../installed_binary.rs"]
mod installed_binary;
#[path = "../machine_status.rs"]
mod machine_status;
#[path = "../model_bin_wiring.rs"]
mod model_bin_wiring;
#[path = "../no_hooks_pointer.rs"]
mod no_hooks_pointer;
#[path = "../overlap_notice.rs"]
mod overlap_notice;
#[path = "../passive_claims.rs"]
mod passive_claims;
#[path = "../pr_line_hint.rs"]
mod pr_line_hint;
#[path = "../pre_edit_warn.rs"]
mod pre_edit_warn;
#[path = "../prefinish.rs"]
mod prefinish;
#[path = "../settings_read.rs"]
mod settings_read;
#[path = "../stats_check.rs"]
mod stats_check;
#[path = "../stop_mail_hook.rs"]
mod stop_mail_hook;
#[path = "../toolguard.rs"]
mod toolguard;

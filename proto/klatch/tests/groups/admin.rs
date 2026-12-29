//! The admin passphrase, recovery, scrub and golden terminal text (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../admin_proof.rs"]
mod admin_proof;
#[path = "../admin_proof_passphrase.rs"]
mod admin_proof_passphrase;
#[path = "../admin_proof_terminal.rs"]
mod admin_proof_terminal;
#[path = "../admin_recover_code_not_argv.rs"]
mod admin_recover_code_not_argv;
#[path = "../admin_recover_label.rs"]
mod admin_recover_label;
#[path = "../admin_restore_no_store.rs"]
mod admin_restore_no_store;
#[path = "../admin_scrub_add_terms_not_argv.rs"]
mod admin_scrub_add_terms_not_argv;
#[path = "../golden_admin_audit_proof.rs"]
mod golden_admin_audit_proof;
#[path = "../golden_admin_limits.rs"]
mod golden_admin_limits;
#[path = "../golden_admin_prompts.rs"]
mod golden_admin_prompts;
#[path = "../golden_admin_refusals.rs"]
mod golden_admin_refusals;
#[path = "../golden_consent_hooks.rs"]
mod golden_consent_hooks;
#[path = "../golden_discovery.rs"]
mod golden_discovery;
#[path = "../golden_helper.rs"]
mod golden_helper;
#[path = "../keys_zeroized_buffers.rs"]
mod keys_zeroized_buffers;
#[path = "../labels.rs"]
mod labels;
#[path = "../leftover_generation.rs"]
mod leftover_generation;
#[path = "../recreate_store.rs"]
mod recreate_store;
#[path = "../role_cli.rs"]
mod role_cli;
#[path = "../room_grantor.rs"]
mod room_grantor;

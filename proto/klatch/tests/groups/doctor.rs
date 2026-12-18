//! `klatch doctor`, the store files, versions and timeouts (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../binstall.rs"]
mod binstall;
#[path = "../cli_parse_errors.rs"]
mod cli_parse_errors;
#[path = "../closed_pipe.rs"]
mod closed_pipe;
#[path = "../doctor.rs"]
mod doctor;
#[path = "../doctor_archives.rs"]
mod doctor_archives;
#[path = "../doctor_codex.rs"]
mod doctor_codex;
#[path = "../doctor_credential_forms.rs"]
mod doctor_credential_forms;
#[path = "../doctor_modes.rs"]
mod doctor_modes;
#[path = "../doctor_passphrase.rs"]
mod doctor_passphrase;
#[path = "../doctor_proof_alarm.rs"]
mod doctor_proof_alarm;
#[path = "../doctor_recovery_attempts.rs"]
mod doctor_recovery_attempts;
#[path = "../doctor_store_open.rs"]
mod doctor_store_open;
#[path = "../features.rs"]
mod features;
#[path = "../lock_timeout_exit.rs"]
mod lock_timeout_exit;
#[path = "../store_modes.rs"]
mod store_modes;
#[path = "../version.rs"]
mod version;
#[path = "../version_commit.rs"]
mod version_commit;

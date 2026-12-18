//! Checks over the source, the documents and the release files (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../authz_audit.rs"]
mod authz_audit;
#[path = "../convention.rs"]
mod convention;
#[path = "../conventions_doc.rs"]
mod conventions_doc;
#[path = "../evidence_level_is_display_only.rs"]
mod evidence_level_is_display_only;
#[path = "../facilitator_brief.rs"]
mod facilitator_brief;
#[path = "../factory_conventions.rs"]
mod factory_conventions;
#[path = "../factory_queue_decisions.rs"]
mod factory_queue_decisions;
#[path = "../hub_files_stay_split.rs"]
mod hub_files_stay_split;
#[path = "../hygiene.rs"]
mod hygiene;
#[path = "../identity_env_isolation.rs"]
mod identity_env_isolation;
#[path = "../release_docs.rs"]
mod release_docs;
#[path = "../release_scope_docs.rs"]
mod release_scope_docs;
#[path = "../releasing_pqc_signing_watch.rs"]
mod releasing_pqc_signing_watch;
#[path = "../rust_version.rs"]
mod rust_version;
#[path = "../security_md_after_review_checklist.rs"]
mod security_md_after_review_checklist;
#[path = "../security_md_crypto_inventory.rs"]
mod security_md_crypto_inventory;
#[path = "../security_md_failure_limits.rs"]
mod security_md_failure_limits;
#[path = "../security_md_macos_keystore.rs"]
mod security_md_macos_keystore;
#[path = "../security_md_pq_readiness.rs"]
mod security_md_pq_readiness;
#[path = "../security_md_review_corrections.rs"]
mod security_md_review_corrections;
#[path = "../security_md_same_user_custody.rs"]
mod security_md_same_user_custody;
#[path = "../security_review_pack.rs"]
mod security_review_pack;

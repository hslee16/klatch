//! The tests that run the server as a child process (daemon, client, HTTP, MCP and webhook routes), in one test binary
//! (#2945: cargo links one binary per target, so each file here is a module). A new test file for this group goes in this
//! directory with a `mod` line below.

#[path = "../../../klatch/tests/common/orphan_guard.rs"]
mod orphan_guard;

/// Issuing a credential and opening a store read this process's environment: one test of this binary at a time sets it.
static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

mod client_http;
mod client_socket;
mod daemon;
mod forwarded_audit;
mod forwarded_report;
mod http_wire;
mod keyless_worker_cli;
mod mcp_http;
mod self_stats;
mod stats_scope;
mod webhook_intake;
mod wire_http_golden;

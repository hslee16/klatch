//! `serve`, the wire protocol, the clients, MCP and ACP (#2945): one test binary, each file of `tests/` named here is a module of it.
//! A file declares `mod common;` for itself, so the helpers are compiled once per module that uses them.
#![allow(clippy::duplicate_mod)]

#[path = "../acp.rs"]
mod acp;
#[path = "../client.rs"]
mod client;
#[path = "../client_child.rs"]
mod client_child;
#[path = "../client_methods.rs"]
mod client_methods;
#[path = "../client_params.rs"]
mod client_params;
#[path = "../mcp.rs"]
mod mcp;
#[path = "../protocol_fuzz.rs"]
mod protocol_fuzz;
#[path = "../replay_stdio.rs"]
mod replay_stdio;
#[path = "../serve.rs"]
mod serve;
#[path = "../session_hostile.rs"]
mod session_hostile;
#[path = "../session_reissue_stdio.rs"]
mod session_reissue_stdio;
#[path = "../shared_forward.rs"]
mod shared_forward;
#[path = "../stream.rs"]
mod stream;
#[path = "../wire_methods.rs"]
mod wire_methods;

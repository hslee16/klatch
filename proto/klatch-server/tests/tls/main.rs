//! The tests of the TLS, loopback HTTP and WebSocket listeners that drive a server through `tests/tls_common`, in one test
//! binary (#2945: cargo links one binary per target, so each file here is a module). They share the one `ENV` lock of
//! `tls_common::wire`. A new test file for this group goes in this directory with a `mod` line below.

#[path = "../tls_common/mod.rs"]
mod tls_common;

mod http_post_401_drain;
mod http_preauth;
mod mcp_caps;
mod session_idle_end;
mod session_reissue;
mod stream_caps;
mod stream_caps_end;
mod tls_bridge_limits;
mod tls_crl;
mod tls_crl_chain;
mod tls_crl_intermediates;
mod tls_crl_intermediates_reload;
mod tls_crl_issuer;
mod tls_flood;
mod tls_listener;
mod tls_pump;
mod tls_reload;
mod tls_replay;
mod tls_wire;
mod ws_caps;
mod ws_limits;
mod ws_wire;

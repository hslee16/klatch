//! The tests of the TLS, loopback HTTP and WebSocket listeners that drive a server through `tests/tls_common`, in one test
//! binary (#2945: cargo links one binary per target, so each file here is a module). They share the one `ENV` lock of
//! `tls_common::wire`. The TLS and WebSocket modules need `--features remote-listeners` (#3264). A new test file for this group goes in this directory with a `mod` line below.

#[path = "../tls_common/mod.rs"]
mod tls_common;

mod http_preauth;
mod mcp_caps;
mod session_idle_end;
mod session_reissue;
mod stream_caps;
mod stream_caps_end;
#[cfg(feature = "remote-listeners")]
mod tls_bridge_limits;
#[cfg(feature = "remote-listeners")]
mod tls_crl;
#[cfg(feature = "remote-listeners")]
mod tls_crl_chain;
#[cfg(feature = "remote-listeners")]
mod tls_crl_intermediates;
#[cfg(feature = "remote-listeners")]
mod tls_crl_intermediates_reload;
#[cfg(feature = "remote-listeners")]
mod tls_crl_issuer;
#[cfg(feature = "remote-listeners")]
mod tls_flood;
#[cfg(feature = "remote-listeners")]
mod tls_listener;
#[cfg(feature = "remote-listeners")]
mod tls_pump;
#[cfg(feature = "remote-listeners")]
mod tls_reload;
#[cfg(feature = "remote-listeners")]
mod tls_replay;
#[cfg(feature = "remote-listeners")]
mod tls_wire;
#[cfg(feature = "remote-listeners")]
mod ws_caps;
#[cfg(feature = "remote-listeners")]
mod ws_limits;
#[cfg(feature = "remote-listeners")]
mod ws_wire;

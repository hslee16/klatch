//! klatch: a substrate for agent rooms. One package, three ways in.
//!
//! - **The command line** (`klatch`, feature `cli`, on by default): the binary an agent's hooks call.
//! - **The wire protocol and the Rust client** ([`protocol`], [`client`], feature `client`): newline-delimited JSON to
//!   `klatch serve --stdio`, with nothing but serde. Depend on `klatch` with `default-features = false` and
//!   `features = ["client"]` to get only these.
//! - **The domain types** ([`domain`], always built): pure logic with no I/O and no dependencies.
//!
//! The engine modules (`store`, `keys`, `gateway`, `session`, `harness`) are the binary's internals. They are public so
//! the binary and the tests can reach them, hidden from the documentation, and **carry no stability promise**.
//!
//! This is an early pre-release with no outside security review: not for sensitive data.

pub mod domain;

// Used only by the members of the command line (`member`, `harness`), which need `libc`.
#[cfg(feature = "cli")]
mod bounded_read;

// The thread primitives (std, or Shuttle's under `--cfg shuttle`) and `within` (#406).
pub mod sync;

// Bounded proofs (#404); only `cargo kani` sets cfg(kani), so no build or test run sees this module.
#[cfg(kani)]
mod kani_proofs;

// Randomized-schedule tests (#406); only a build with `--cfg shuttle` (proto/scripts/shuttle) compiles this.
#[cfg(all(test, shuttle, feature = "cli"))]
mod shuttle_tests;

#[cfg(feature = "client")]
pub mod client;
// Jev as judge and facilitator advisor (#898): wire types, adapter over `HostedTransport`, threshold helper.
#[cfg(feature = "client")]
pub mod jev;
#[cfg(feature = "client")]
pub mod protocol;

// Which exit code a failed command ends with (#2972).
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod exit_code;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod gateway;
// A keyless worker's commands over the gateway's socket (#2853): no store, no key.
#[cfg(all(unix, feature = "cli", feature = "cli-gateway"))]
#[doc(hidden)]
pub mod gateway_cli;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod harness;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod hooks;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod keys;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod mediator;
// The member setup `klatch mcp --stdio` and the other member commands share (#1062): a narrow facade.
#[cfg(feature = "cli")]
pub mod member;
// The human's proof for admin, launcher and keystore acts: the admin passphrase (#1233).
#[cfg(feature = "cli")]
pub mod proof;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod router;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod session;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod store;

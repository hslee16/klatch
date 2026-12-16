The klatch-server integration tests are grouped into a few test binaries (#2945).

Cargo links every top-level `tests/*.rs` as its own binary. The files of `klatch-server` are now modules of three targets,
`tests/tls` (the users of `tests/tls_common`), `tests/wire` (the server as a child process) and `tests/local` (command
line, stdio channel, source layout). The `wire` files each had their own `ENV` lock around `set_var`; in one process they
share one lock. `no_network`, `no_network_ws` and `route_audit` stay separate binaries: each compiles the shared source
scanner with its own tests, so grouping them would have run fewer tests, and documents pin them by path.
`http_post_401_drain` also stays alone: it sets up a rig (which changes the environment) without the `ENV` lock, on
purpose, and grouped it failed a neighbour under `cargo test`. A grouped file takes `ENV` for any such rig.

A new top-level file still runs as its own binary, so branches that add one stay correct. A file inside a group directory
needs its `mod` line; `release/check-test-modules.sh` fails without it. The `klatch` crate is not grouped yet.

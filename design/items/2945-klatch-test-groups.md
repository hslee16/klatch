The klatch integration tests are grouped by module includes, with no file moved (#2945; no schema change; 2026-12-17).
Cargo links every test target, and each one links the whole library. `klatch` had 188. It now sets `autotests = false`
and names its targets: a root in `tests/groups` includes each file as `#[path = "../x.rs"] mod x;`. No file is moved or
joined to another, so per-file code health and history stay as they are. This differs from `klatch-server`, whose files
moved into group directories.

   A new file in `tests/` no longer runs by itself. `release/check-test-modules.sh` fails when a file is in no root and
   is no target, when it would run twice, and when a root has no target.

   A file declares `mod common;` for itself, so one group holds several compiled copies of the helpers, each with its own
   statics. The directory counter of `test_dir.rs` was one: two copies would have made the same name and removed each
   other's directory. It now creates the directory and passes over a name that exists, so it no longer clears a
   leftover of an earlier process with the same id.

   Some files keep a target of their own, with the reason beside each in `Cargo.toml`: they change this process's
   environment, a script or `release/test-clock.list` runs them alone, they depend on the machine, or a source scan
   requires it (`no_telemetry` and `harness_peer_identity`).

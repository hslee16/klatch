//! R24 (#80): no telemetry, no third-party calls, no unverified remote installer. This is an audit by inspection: it
//! checks what the binary could do (its dependencies and its source), not what it did on one run, and it cannot prove a
//! negative about code it does not read. What it pins is that nothing in klatch opens a network connection or runs a
//! network program, and that the documents never tell anyone to pipe a downloaded script into a shell.
//!
//! A tripwire, not a proof (#1787): the scans read source text with a tokenizer (`tests/net_scan`), so they stop the
//! obvious and the cheap evasions, and they cannot see what macros build from names, `crate::` or re-exported paths,
//! `cfg_attr`, `include!(concat!(..))`, a build script that emits `cargo:rustc-cfg=test`, or symbols resolved at run time.
//! The real boundary is the dependency-tree tests (no networking crate in the tree or in `Cargo.lock`), the exact-line
//! allowlists with their reasons, and review. `net_scan/mod.rs` says the same at more length.
//!
//! The rules live in `tests/telemetry_guard` (the file lists, the allowances, the scans and the planted sources), and so
//! do the tests that hold the crate to them (#1441): this file is the test binary's entry point, and its tests run as
//! `telemetry_guard::<module>::<test>` (they ran at the top level of this binary before the split).

mod net_scan;
mod telemetry_guard;
// the planted-layout tests of the guard make their directories with `TestDir` (#812, #995)
#[allow(dead_code)]
#[path = "../src/store/test_dir.rs"]
mod test_dir;

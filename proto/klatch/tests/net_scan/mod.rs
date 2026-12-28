//! The source scanner behind the no-network guards of `klatch` (`no_telemetry.rs`) and `klatch-server`
//! (`no_network.rs`, which includes this file with `#[path]`; a test helper shared between the two crates without a
//! dependency). Not a test file.
//!
//! It is a real tokenizer, not a line search: comments (line, block, nested) are removed and string, raw string and
//! char literals stay single tokens, so a `//` inside a string no longer hides the rest of a line, a path split over
//! lines or written with spaces reads as one path, and `use` trees (braces, `self`, `as`, globs) are expanded to full
//! paths. It does not parse anything else and it cannot see code a macro writes. `syn` was not used: it is in the lock
//! file only as the build-time dependency of the derive macros, a dev-dependency on it would turn on parser features for
//! it and add a node to `THIRD-PARTY-LICENSES.txt` and the audit, for an audit that needs about three hundred lines.
//!
//! What it reports, whatever the file: a `libc` name that makes, binds, connects, sends through or resolves for a socket,
//! raw `syscall`s and `SYS_` numbers, the `exec` family, `system`, `popen` and `posix_spawn`, however `libc` is spelled
//! (`libc::x`, `::libc::x`, `libc :: x`, an alias from `use libc as l`, `use libc::{self as l}` or `extern crate libc as
//! l`, a name imported alone, in braces or by glob); other network APIs by module path; resolvers; `extern` blocks that
//! declare such a function, with or without an ABI string; any `#[link_name]`; inline assembly; a symbol looked up at
//! run time; an alias of `Command` and a glob of `std::process`. The callers decide which findings a file may keep.
//!
//! **What this is and is not.** This is a tripwire over source text, not a proof that the crate opens no network
//! connection and starts no unlisted program. A scan of text cannot see code that macros build from names (`$a::$b`,
//! `fn $n`), a path that goes through `crate::`, `self::`, `super::` or a re-export (`pub use ::libc as sys`) defined in
//! another file, `cfg_attr` that adds `link_name` or `path`, `include!(concat!(..))`, a build script that emits
//! `cargo:rustc-cfg=test`, a symbol resolved at run time through a table, or a descriptor inherited from the parent. The
//! real boundary is elsewhere: the dependency-tree tests (no networking crate in the tree, none in `Cargo.lock` outside the
//! `jev-http` feature of klatch-bench), review of every allowlist line (exact file, exact line, a reason), and the code review of
//! what the tree does let in. A new evasion found is a ticket and, if cheap, a self-test here (#1787). The accepted limits
//! are listed in SECURITY.md, "Known limits of the source guards".
#![allow(dead_code)]
//
// The scanner is split by concern: `lex` (the tokenizer and the token helpers), `paths` (use trees, inline paths, type
// aliases, associated calls), `rules` (the pattern lists and `findings`), `items` (`mod` declarations, `#[path]` and
// `include!` targets, `Command` uses, the sources to scan), `gated` (what a `#[cfg(test)]` gates), and the self-test
// sources in `cases`, `lexer_cases`, `item_cases` and `gated_cases`. Every public name stays at `net_scan::name`. Each test binary that
// includes the scanner uses a different part of it, so a re-export one binary does not use is allowed.

mod cases;
mod gap_cases;
mod gated;
mod gated_cases;
mod item_cases;
mod items;
mod lex;
mod lexer_cases;
mod manifest;
mod manifest_cases;
mod paths;
mod rules;

#[allow(unused_imports)]
pub use cases::{check_unclosed_attributes, clean_sources, evasions, path_evasions};
#[allow(unused_imports)]
pub use gated::{in_test_item, shipped_code, test_item_ranges};
#[allow(unused_imports)]
pub use items::{
    CommandUse, ModDecl, command_new_calls, command_uses, crate_sources, declared_under_cfg_test,
    declared_with_attr, mod_decls, path_decls, path_targets, resolve_relative, with_included,
};
#[allow(unused_imports)]
pub use lex::{
    Kind, Tok, brackets_balance, ids, is_rust_whitespace, strings, strip_comments, tokenize,
};
#[allow(unused_imports)]
pub use lexer_cases::{check_lexer_cases, lexer_cases};
#[allow(unused_imports)]
pub use manifest::manifest_problems;
#[allow(unused_imports)]
pub use manifest_cases::check_manifest_cases;
#[allow(unused_imports)]
pub use paths::{PathUse, assoc_calls, assoc_calls_aliased, path_uses, paths, type_aliases};
#[allow(unused_imports)]
pub use rules::{
    DYNAMIC_LOOKUP, Finding, LIBC_NET_CALLS, LIBC_NET_NAMES, LIBC_NET_PREFIXES, LIBC_SPAWN_CALLS,
    NET_MODULES, RESOLVERS, findings,
};

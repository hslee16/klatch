//! The self-test sources of the gaps the reviews of the first guards left open (#1787, #1790): each is valid Rust that the
//! guards passed until the case was planted, and each must now be reported in a file with no allowance. What a source
//! scan still cannot see (an alias another file defines and a `use` of it, a macro that builds the path from names the
//! caller passes) stays a known limit, written in `mod.rs`.

/// `(what, source)`: reported by `findings` and `path_targets`, so by both guards.
pub const GAP_EVASIONS: &[(&str, &str)] = &[
    (
        "libc through super::",
        "fn f() { unsafe { super::libc::connect(1, 2, 3) }; }\n",
    ),
    (
        "libc through crate::",
        "fn f() { unsafe { crate::libc::connect(1, 2, 3) }; }\n",
    ),
    (
        "libc through self::",
        "fn f() { unsafe { self::libc::socket(1, 2, 3) }; }\n",
    ),
    (
        "libc through super::super::",
        "fn f() { unsafe { super::super::libc::bind(1, 2, 3) }; }\n",
    ),
    (
        "a use of libc through crate::",
        "use crate::libc::{socket, connect};\n",
    ),
    (
        "a pub re-export of libc under a new name",
        "pub use ::libc as sys;\n",
    ),
    (
        "a pub(crate) re-export of libc",
        "pub(crate) use libc as sys;\n",
    ),
    (
        "a macro that gets the crate and the call",
        "macro_rules! m { ($a:ident, $b:ident) => { unsafe { $a::$b(1, 2, 3) } }; }\n",
    ),
    (
        "a macro that builds an extern block",
        "macro_rules! m { ($n:ident) => { unsafe extern \"C\" { fn $n(a: i32) -> i32; } }; }\n",
    ),
    (
        "a link_name added by cfg_attr",
        "unsafe extern \"C\" { #[cfg_attr(all(), link_name = \"socket\")] fn s(a: i32) -> i32; }\n",
    ),
    (
        "an include of a path built at compile time",
        "include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/x.rs\"));\n",
    ),
    (
        "a build script that turns cfg(test) on",
        concat!("fn main() { println!(\"cargo:rustc-", "cfg=test\"); }\n"),
    ),
    (
        "a build script that turns cfg(test) on, new syntax",
        concat!("fn main() { println!(\"cargo::rustc-", "cfg=test\"); }\n"),
    ),
    (
        "a flag that turns cfg(test) on",
        concat!("const FLAGS: &str = \"--cfg", " test\";\n"),
    ),
    ("naked_asm", "fn f() { core::arch::naked_asm!(\"ret\"); }\n"),
    (
        "a #[path] inside an inline mod (rustc resolves it against the mod's directory)",
        "mod outer { #[path = \"../main.rs\"] mod inner; }\n",
    ),
    (
        "a #[path] added by cfg_attr inside an inline mod",
        "mod outer { #[cfg_attr(all(), path = \"../main.rs\")] mod inner; }\n",
    ),
    (
        "a #[path] inside nested inline mods",
        "mod a { fn f() {} mod b { #[path = \"../main.rs\"] mod c; } }\n",
    ),
];

/// The libc names the first lists missed (#1787 6): more resolvers, a file-to-socket copy, a resolver state and a program
/// start by directory descriptor.
pub const MISSED_LIBC_CALLS: &[&str] = &[
    "gethostbyname2",
    "gethostbyname_r",
    "gethostbyname2_r",
    "gethostbyaddr_r",
    "getservbyname",
    "getservbyport",
    "res_ninit",
    "res_nquery",
    "res_nsearch",
    "sendfile",
    "execveat",
];

/// One source per missed libc name, by path and by import: `(what, source)`.
pub fn missed_libc_evasions() -> Vec<(&'static str, String)> {
    let mut v = Vec::new();
    for call in MISSED_LIBC_CALLS {
        v.push((
            "a libc name the first lists missed, by path",
            format!("fn f() {{ unsafe {{ libc::{call}(1, 2, 3) }}; }}\n"),
        ));
        v.push((
            "a libc name the first lists missed, by import",
            format!("use libc::{call};\n"),
        ));
    }
    v
}

/// Sources the gap checks must leave alone: `(what, source)`.
pub const GAP_CLEAN: &[(&str, &str)] = &[
    (
        "a macro that names its own crate",
        "macro_rules! m { () => { $crate::helper() }; }\n",
    ),
    (
        "a pub use of a libc type",
        "pub use libc::{c_int, pid_t};\n",
    ),
    (
        "super paths to the crate's own items",
        "use super::helper; fn f() { super::other::g(); self::h(); crate::util::i(); }\n",
    ),
    (
        "an include of a string literal",
        "const T: &str = include_str!(concat!(env!(\"OUT_DIR\"), \"/t.txt\"));\n",
    ),
    (
        "an inline mod beside a #[path] mod and after one",
        "mod a { fn f() {} }\n#[path = \"../main.rs\"] mod b;\nmod c { fn g() {} }\n",
    ),
    (
        "a cfg_attr that adds a derive",
        "#[cfg_attr(test, derive(Debug))]\nstruct S;\n",
    ),
    (
        "a string that names cfg and test apart",
        "const A: &str = \"cargo:rustc-cfg=docsrs\"; const B: &str = \"a test\";\n",
    ),
];

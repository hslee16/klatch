//! The self-test sources of the scanner: snippets it must flag (each a blind spot it once had) and snippets it must
//! pass.

/// Snippets that must give at least one raw echo.
pub(super) const FLAGGED: &[(&str, &str)] = &[
    (
        "plain inline",
        r#"fn f() { return Err(Error::Invalid(format!("bad: {member}"))); }"#,
    ),
    (
        "debug inline",
        r#"fn f() { Err(Error::Invalid(format!("bad: {label:?}"))) }"#,
    ),
    (
        "positional",
        r#"fn f() { Err(Error::Invalid(format!("bad: {}", name))) }"#,
    ),
    (
        "multi-line layout",
        "fn f() {\n    return Err(Error::Invalid(format!(\n        \"bad {} thing: {}\",\n        what,\n        member\n    )));\n}",
    ),
    (
        "semicolon in the literal",
        r#"fn f() { Err(Error::Invalid(format!("a; b {member}"))) }"#,
    ),
    (
        "brace in the literal",
        r#"fn f() { Err(Error::Invalid(format!("{{ok}} {member}"))) }"#,
    ),
    (
        "reference",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", &member))) }"#,
    ),
    (
        "field",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", spec.member))) }"#,
    ),
    (
        "index",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", names[i]))) }"#,
    ),
    (
        "concatenation",
        r#"fn f() { Err(Error::Invalid("bad: ".to_string() + member)) }"#,
    ),
    (
        "message built before the constructor",
        "fn f() { let msg = format!(\"bad {}\", member); Err(Error::Invalid(msg)) }",
    ),
    (
        "refusal reason as a variable",
        "fn f() { let why = format!(\"no {act}\"); Err(Error::Refused { rule: \"r\".into(), reason: why }) }",
    ),
    (
        "refusal reason inline",
        "fn f() { Err(Error::Refused { rule: \"r\".into(), reason: format!(\"no {act}\") }) }",
    ),
    (
        "conflict",
        "fn f() { Err(Error::Conflict { path: format!(\"{path}\"), owner: o }) }",
    ),
    (
        "a local closure that makes the refusal",
        r#"fn f() { reserved(&format!("belongs to run {id}")) }"#,
    ),
    (
        "the invalid helper",
        r#"fn f() { invalid(ok, format!("bad {tool}"))?; }"#,
    ),
    (
        "Error::Bad",
        r#"fn f() { Err(Error::Bad(format!("bad key {name}"))) }"#,
    ),
    (
        "fail_with",
        r#"fn f() { vec![fail_with(id, "c", format!("unknown {method}"))] }"#,
    ),
    (
        "rpc_error",
        r#"fn f() { Err(rpc_error(C, format!("no tool {other}"))) }"#,
    ),
    (
        "plain Err(String)",
        r#"fn f() -> Result<(), String> { Err(format!("bad hook {event}")) }"#,
    ),
    (
        "a name outside any list",
        r#"fn f() { Err(Error::Invalid(format!("{act} is not an act"))) }"#,
    ),
    (
        "named argument",
        r#"fn f() { Err(Error::Invalid(format!("bad {x}", x = member))) }"#,
    ),
    (
        "xshown is not shown",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", xshown(member)))) }"#,
    ),
    (
        "shown(..).field is not shown",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", shown(member).len_x))) }"#,
    ),
    (
        "code after a cfg(test) module",
        "#[cfg(test)]\nmod tests { fn t() {} }\nfn f() { Err(Error::Invalid(format!(\"bad {member}\"))) }",
    ),
    (
        "code after a cfg(test) function",
        "#[cfg(test)]\nfn t() { let _ = 1; }\nfn f() { Err(Error::Invalid(format!(\"bad {member}\"))) }",
    ),
];

/// Helpers, builders and other shapes (#1777): the named argument must be the one found.
pub(super) const FLAGGED_ARG: &[(&str, &str, &str)] = &[
    (
        "a helper closure that makes the error",
        "fn f() { let no = |why: String| Err(Error::Invalid(why)); return no(format!(\"{to} did not ask\")); }",
        "to",
    ),
    (
        "a helper function that makes the error",
        "fn refuse(why: String) -> Error { Error::Refused { rule: \"r\".into(), reason: why } }\nfn g() { let _ = refuse(format!(\"room {room} is closed\")); }",
        "room",
    ),
    (
        "a helper through ok_or_else",
        "fn refuse(why: String) -> Error { Error::Invalid(why) }\nfn g(x: Option<u8>) { let _ = x.ok_or_else(|| refuse(format!(\"room {room} gone\"))); }",
        "room",
    ),
    (
        "a typed let",
        "fn f() { let msg: String = format!(\"bad {member}\"); Err(Error::Invalid(msg)) }",
        "member",
    ),
    (
        "a let filled by a match",
        "fn f() { let reason = match x { A => format!(\"{} is not a reviewer\", who.member), B => String::new() }; Err(Error::Refused { rule: \"r\".into(), reason }) }",
        "who.member",
    ),
    (
        "push_str into a message",
        "fn f() { let mut m = String::from(\"bad \"); m.push_str(member); Err(Error::Invalid(m)) }",
        "member",
    ),
    (
        "to_string with no format",
        "fn f() { Err(Error::Invalid(member.to_string())) }",
        "member.to_string()",
    ),
    (
        "clone with no format",
        "fn f() { Err(Error::Invalid(member.clone())) }",
        "member.clone()",
    ),
    (
        "bail",
        "fn f() -> R { bail!(\"unknown scope {other:?}\") }",
        "other",
    ),
    ("anyhow", "fn f() -> R { Err(anyhow!(\"bad {x}\")) }", "x"),
    (
        "format with brackets",
        "fn f() { Err(Error::Invalid(format![\"bad {member}\"])) }",
        "member",
    ),
    (
        "a Display impl outside error.rs",
        "impl fmt::Display for Thing { fn fmt(&self, f: &mut F) -> R { write!(f, \"thing {name}\") } }",
        "name",
    ),
    (
        "a function that returns the text",
        "fn reason(who: &str) -> String { format!(\"{who} is not\") }\nfn g() { Err(Error::Invalid(reason(x))) }",
        "who",
    ),
    (
        "cap is not a number",
        "fn f() { Err(Error::Invalid(format!(\"agent cap {cap}\"))) }",
        "cap",
    ),
    (
        "next is not a number",
        "fn f() { Err(Error::Invalid(format!(\"then {next}\"))) }",
        "next",
    ),
    (
        "n is not a number",
        "fn f() { Err(Error::Invalid(format!(\"ref {n}\"))) }",
        "n",
    ),
];

/// Shapes near the flagged ones that are not raw echoes.
pub(super) const NOT_FLAGGED: &[(&str, &str)] = &[
    (
        "#1920 tracing fields that are literals and numbers",
        "fn f() { tracing::warn!(count = 3, kind = \"a\", \"text\"); }",
    ),
    (
        "#1920 a tracing field that is shown",
        "fn f(m: &str) { tracing::warn!(m = %shown(m), \"text\"); }",
    ),
    (
        "#1920 a tracing field that is a displayed constant and a debug literal",
        "fn f() { tracing::warn!(limit = %MAX_ROOMS, kind = ?\"a\", \"text\"); }",
    ),
    (
        "#1920 a tracing target and a literal message",
        "fn f() { warn!(target: \"t\", \"text\"); }",
    ),
    (
        "a literal to_string",
        "fn f() { Err(Error::Invalid(\"bad\".to_string())) }",
    ),
    (
        "String::from",
        "fn f() { Err(Error::Invalid(String::from(\"bad\"))) }",
    ),
    ("a literal bail", "fn f() -> R { bail!(\"no\") }"),
    (
        "a shown bail",
        "fn f() -> R { bail!(\"bad {}\", shown(x)) }",
    ),
    (
        "a shown push_str",
        "fn f() { let mut m = String::new(); m.push_str(&shown(member)); Err(Error::Invalid(m)) }",
    ),
    (
        "a helper called with shown",
        "fn refuse(why: String) -> Error { Error::Invalid(why) }\nfn g() { let _ = refuse(format!(\"room {}\", shown(room))); }",
    ),
];

/// Shapes that are safe.
pub(super) const SAFE: &[(&str, &str)] = &[
    (
        "shown",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", shown(member)))) }"#,
    ),
    (
        "shown by path",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", crate::domain::shown(member)))) }"#,
    ),
    (
        "shown_path of a path (#1805)",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", shown_path(&path)))) }"#,
    ),
    (
        "shown of a reference",
        r#"fn f() { Err(Error::Invalid(format!("bad {}", shown(&names[i])))) }"#,
    ),
    (
        "a number",
        r#"fn f() { Err(Error::Invalid(format!("no message {seq}"))) }"#,
    ),
    (
        "a constant",
        r#"fn f() { Err(Error::Invalid(format!("at most {MAX_POST_BYTES}"))) }"#,
    ),
    (
        "a literal",
        r#"fn f() { Err(Error::Invalid("bad name".into())) }"#,
    ),
    (
        "a format with no argument",
        r#"fn f() { Err(Error::Invalid(format!("bad name"))) }"#,
    ),
    (
        "a format outside any error",
        r#"fn f() { let s = format!("{member}"); log(s); }"#,
    ),
    (
        "a cfg(test) module",
        "#[cfg(test)]\nmod tests { fn t() { Err(Error::Invalid(format!(\"{member}\"))) } }",
    ),
    ("a cfg(test) use", "#[cfg(test)]\nuse a::b;\nfn f() {}"),
    (
        "a comment",
        "fn f() { // Err(Error::Invalid(format!(\"{member}\")))\n}",
    ),
    (
        "a string that looks like code",
        r#"fn f() { let _ = "Error::Invalid(format!(\"{member}\"))"; }"#,
    ),
];

/// Display of an error: every `write!` in `domain/error.rs`, and a Display impl in every file.
pub(super) const DISPLAY: &str =
    r#"impl Display for Error { fn fmt(&self, f: &mut F) -> R { write!(f, "refused: {path}") } }"#;

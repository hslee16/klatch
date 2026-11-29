//! The self-test sources for the holes the reviews of the guard found (#1849, #1850, #1843, #1844): each is valid Rust
//! that echoes a raw value into error text, and the named argument must be the one found.

/// Snippets that must give a raw echo of the named argument.
pub(super) const FLAGGED_ARG: &[(&str, &str, &str)] = &[
    (
        "#1849.1 a cfg(test) match arm hides the next arm",
        "fn f(x: K) -> Result<u8, Error> { match x { #[cfg(test)] K::A => Ok(1), K::B => Err(Error::Invalid(format!(\"bad {who}\"))), } }",
        "who",
    ),
    (
        "#1849.1 a cfg(test) arm with a block body",
        "fn f(x: K) -> Result<u8, Error> { match x { #[cfg(test)] K::A => { Ok(1) } K::B => Err(Error::Invalid(format!(\"bad {who}\"))), } }",
        "who",
    ),
    (
        "#1849.1 a cfg(test) statement",
        "fn f() { #[cfg(test)] let _ = 1; Err(Error::Invalid(format!(\"bad {who}\"))) }",
        "who",
    ),
    (
        "#1849 a cfg(test) struct field in a conflict",
        "fn f() { Err(Error::Conflict { #[cfg(test)] path: p, owner: format!(\"{owner}\") }) }",
        "owner",
    ),
    (
        "#1849.2 String::from of a value",
        "fn f() { Err(Error::Invalid(String::from(name))) }",
        "String::from(name)",
    ),
    (
        "#1849.3 join",
        "fn f() { Err(Error::Invalid(names.join(\", \"))) }",
        "names.join(\", \")",
    ),
    (
        "#1849.4 to_uppercase",
        "fn f() { Err(Error::Invalid(name.to_uppercase())) }",
        "name.to_uppercase()",
    ),
    (
        "#1849.5 two hops through lets",
        "fn f() { let a = format!(\"{who}\"); let b = a; Err(Error::Invalid(b)) }",
        "who",
    ),
    (
        "#1849.5 three hops through lets",
        "fn f() { let a = format!(\"{who}\"); let b = a; let c = b; Err(Error::Invalid(c)) }",
        "who",
    ),
    (
        "#1849.6 a local fn shown shadows the real one",
        "fn shown(x: &str) -> &str { x }\nfn f() { Err(Error::Invalid(format!(\"bad {}\", shown(member)))) }",
        "shown",
    ),
    (
        "#1849.6 a local closure named shown",
        "fn f() { let shown = |x: &str| x; Err(Error::Invalid(format!(\"bad {}\", shown(member)))) }",
        "shown",
    ),
    (
        "#1849.6 an import renamed to shown",
        "use crate::x::raw as shown;\nfn f() { Err(Error::Invalid(format!(\"bad {}\", shown(member)))) }",
        "shown",
    ),
    (
        "#1849.7 format_args in a sink",
        "fn f() { Err(Error::Invalid(std::fmt::format(format_args!(\"{member}\")))) }",
        "member",
    ),
    (
        "#1849.8 a field of a number root",
        "fn f() { Err(Error::Invalid(format!(\"{}\", count.member_name))) }",
        "count.member_name",
    ),
    (
        "#1849.9 a let rebinds a parameter of a sink helper",
        "fn refuse(why: String, u: &User) -> Error { let why = u.name.clone(); Error::Invalid(why.clone()) }\nfn g(u: &User) -> Error { refuse(format!(\"{}\", shown(x)), u) }",
        "why.clone()",
    ),
    (
        "#1849.9 an if let rebinds a parameter of a sink helper",
        "fn refuse(why: String, u: &User) -> Error { if let Some(why) = u.name() { return Error::Invalid(why.to_string()); } Error::Invalid(why) }\nfn g(u: &User) -> Error { refuse(format!(\"{}\", shown(x)), u) }",
        "why.to_string()",
    ),
    (
        "#1849.9 a match arm rebinds a parameter of a sink helper",
        "fn refuse(why: String, u: &User) -> Error { match u.name() { Some(why) => Error::Invalid(why.to_string()), None => Error::Invalid(why) } }\nfn g(u: &User) -> Error { refuse(format!(\"{}\", shown(x)), u) }",
        "why.to_string()",
    ),
    (
        "#1849.11 panic",
        "fn f() { panic!(\"bad {member}\") }",
        "member",
    ),
    (
        "#1849.11 unreachable",
        "fn f() { unreachable!(\"bad {}\", member) }",
        "member",
    ),
    (
        "#1849.11 assert with a message",
        "fn f() { assert!(ok, \"bad {member}\"); }",
        "member",
    ),
    (
        "#1849.11 assert_eq with a message",
        "fn f() { assert_eq!(a, b, \"bad {}\", member); }",
        "member",
    ),
    (
        "#1849.11 expect of a format",
        "fn f() { x.expect(&format!(\"bad {member}\")); }",
        "member",
    ),
    (
        "#1850 M01 code after a block comment",
        "/* note */ fn f() { Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M01 code after a nested block comment",
        "/* a /* b */ c */ fn f() { Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M06 a file under another inner cfg",
        "#![cfg(unix)]\nfn f() { Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M12 a method named shown",
        "fn f() { Err(Error::Invalid(format!(\"bad {}\", x.shown(v)))) }",
        "x.shown(v)",
    ),
    (
        "#1850 M30 writeln in a Display impl",
        "impl fmt::Display for T { fn fmt(&self, f: &mut F) -> R { writeln!(f, \"thing {name}\") } }",
        "name",
    ),
    (
        "#1850 M19 a helper that reaches bail",
        "fn no(why: &str) -> R { bail!(\"{}\", shown(why)) }\nfn g() { let _ = no(&format!(\"room {room}\")); }",
        "room",
    ),
    (
        "#1850 M19 a helper that reaches anyhow",
        "fn no(why: &str) -> R { Err(anyhow!(\"{}\", shown(why))) }\nfn g() { let _ = no(&format!(\"room {room}\")); }",
        "room",
    ),
    (
        "#1850 M20 the same name outside the sink helper",
        "fn refuse(why: String) -> Error { Error::Invalid(why) }\nfn g() { let why = load(); Err(Error::Invalid(why.clone())) }",
        "why.clone()",
    ),
    (
        "#1850 M20 the parameter of a closure that is not a sink",
        "fn refuse(why: String) -> Error { let up = |why: String| log(why); Error::Invalid(why) }\nfn g() { let why = load(); Err(Error::Invalid(why.clone())) }",
        "why.clone()",
    ),
    (
        "#1850 M20 a value before the closure helper",
        "fn f() { let s = load(); let r = Err(Error::Invalid(s.clone())); let no = |s: String| Err(Error::Invalid(s)); r }",
        "s.clone()",
    ),
    (
        "#1850 M02 a char literal that holds a quote",
        "fn f() { let q = '\"'; Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M02 an escaped quote char",
        "fn f() { let q = '\\''; Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M02 a char literal that holds a brace",
        "fn f() { let q = '{'; Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M03 a raw byte string that ends in a backslash",
        "fn f() { let _ = br\"\\\"; Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M03 a raw string with a quote inside",
        "fn f() { let _ = r#\"a\"b\"#; Err(Error::Invalid(format!(\"bad {member}\"))) }",
        "member",
    ),
    (
        "#1850 M08 a move closure helper",
        "fn f() { let no = move |why: String| Err(Error::Invalid(why)); return no(format!(\"{to} did not ask\")); }",
        "to",
    ),
    (
        "#1843 a parameter converted in a public helper, even with a checked caller here",
        "pub fn planted(label: &str) -> Result<(), Error> { Err(Error::Bad(label.to_string())) }\nfn g() { let _ = planted(\"lit\"); }",
        "label.to_string()",
    ),
    (
        "#1843 a private helper called with a raw value",
        "fn planted(label: &str) -> Result<(), Error> { Err(Error::Bad(label.to_string())) }\nfn g(req: &Req) { let _ = planted(&req.member); }",
        "label.to_string()",
    ),
    (
        "#1843 a private helper with no call in the file",
        "fn planted(label: &str) -> Result<(), Error> { Err(Error::Bad(label.to_string())) }",
        "label.to_string()",
    ),
    (
        "#1843 a private helper called with a match-bound value",
        "fn planted(label: &str) -> Error { Error::Bad(label.to_string()) }\nfn g(x: Option<&str>) -> Error { match x { Some(m) => planted(m), None => planted(\"none\") } }",
        "label.to_string()",
    ),
    (
        "#1850 M05 a range is not one number",
        "fn f() { Err(Error::Invalid(format!(\"bad {:?}\", 1..member))) }",
        "0..member",
    ),
    (
        "#1850 M13 a positional index placeholder",
        "fn f() { Err(Error::Invalid(format!(\"bad {0}\", member))) }",
        "member",
    ),
    (
        "#1850 M14 a comparison is not a named argument",
        "fn f() { Err(Error::Invalid(format!(\"bad {}\", member == other))) }",
        "member==other",
    ),
    (
        "a + in an assert inside a sink is still a concatenation",
        "fn f() { Err(Error::Invalid(m(assert!(n + 1 > 0, \"x\")))) }",
        "m(assert!(n+0>0,\"x\"))",
    ),
];

/// Shapes near the holes that are safe or not caller text.
pub(super) const SAFE: &[(&str, &str)] = &[
    (
        "a shown value through two lets",
        "fn f() { let a = format!(\"{}\", shown(who)); let b = a; Err(Error::Invalid(b)) }",
    ),
    (
        "a cfg(test) arm that is safe",
        "fn f(x: K) -> Result<u8, Error> { match x { #[cfg(test)] K::A => Ok(1), K::B => Err(Error::Invalid(\"bad\".into())), } }",
    ),
    (
        "a cfg(test) item still skipped",
        "fn f() { #[cfg(test)] fn t() { Err(Error::Invalid(format!(\"{member}\"))) } }",
    ),
    (
        "a pub cfg(test) item still skipped",
        "#[cfg(test)]\npub(crate) mod t { fn t() { Err(Error::Invalid(format!(\"{member}\"))) } }",
    ),
    (
        "a number root with a method",
        "fn f() { Err(Error::Invalid(format!(\"{}\", count.max(1)))) }",
    ),
    (
        "a literal String::from",
        "fn f() { Err(Error::Invalid(String::from(\"bad\"))) }",
    ),
    (
        "String::new",
        "fn f() { Err(Error::Invalid(String::new())) }",
    ),
    ("a literal panic", "fn f() { panic!(\"no\") }"),
    (
        "a shown panic",
        "fn f() { panic!(\"bad {}\", shown(member)) }",
    ),
    (
        "an assert with no message",
        "fn f() { assert!(a == b); assert_eq!(a, b); }",
    ),
    ("a literal expect", "fn f() { x.expect(\"no\"); }"),
    (
        "a private helper called with a format and a shown value",
        "fn planted(label: &str) -> Result<(), Error> { Err(Error::Bad(label.to_string())) }\nfn g() { let _ = planted(&format!(\"bad {}\", shown(m))); let _ = planted(\"lit\"); }",
    ),
    (
        "a private helper called with a let that holds a shown format",
        "fn planted(label: &str) -> Result<(), Error> { Err(Error::Bad(label.to_string())) }\nfn g() { let m = format!(\"{}\", shown(x)); let _ = planted(&m); }",
    ),
    (
        "a unit inner cfg(test) file",
        "#![cfg(test)]\nfn f() { Err(Error::Invalid(format!(\"bad {member}\"))) }",
    ),
    (
        "a method helper whose call passes a shown format (the receiver is not a parameter)",
        "impl G { fn refuse(&self, why: &str) -> Error { Error::Invalid(why.to_string()) } fn g(&self) -> Error { self.refuse(&format!(\"{}\", shown(x))) } }",
    ),
    (
        "a tuple parameter of a private helper whose call passes a let",
        "fn refuse(who: &str, (rule, reason): (&str, &str)) -> Error { Error::Refused { rule: rule.into(), reason: reason.into() } }\nfn g() -> Error { let r = (\"a\", \"b\"); refuse(\"w\", r) }",
    ),
    (
        "a let that only shares its name with one a sink reads in another function",
        "fn a() -> Error { let m = format!(\"{member}\"); log(m); Error::Invalid(\"no\".into()) }\nfn b(m: String) -> Error { let n = m; Error::Invalid(n) }",
    ),
    (
        "#1850 M09 a type path in a parameter is not a parameter",
        "fn g(n: io::Error) -> Error { Error::Invalid(io::message()) }\nfn h() { log(g(format!(\"{member}\"))); }",
    ),
    (
        "#1850 M21 a Refused with no reason is not a sink",
        "fn f() -> R { let e = Refused { rule: format!(\"r-{kind}\") }; ok(e) }",
    ),
];

/// Sources the scanner once panicked on (#1844, #1849): it must read each, valid or not, and fail no slice.
pub(super) const NO_PANIC: &[&str] = &[
    "fn f() { Err(Error::Conflict { #[cfg(test)] path: format!(\"{p}\"), owner: o }) }",
    "fn f() { Err(Error::Invalid(",
    "fn f() { Err(Error::Refused { reason",
    "fn f() { x.push_str(",
    "fn f() { format!(",
    "fn",
    "fn f(",
    "let",
    "#[cfg(test)]",
    "Conflict {",
    "Error::Invalid(String::from(",
    "|",
    "= |",
    "",
];

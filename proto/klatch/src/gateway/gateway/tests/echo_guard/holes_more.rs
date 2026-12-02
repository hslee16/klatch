//! The self-test sources for the holes of the review of #1871 (#1873) and the moved values of #1870: each is valid
//! Rust that echoes a raw value into error text, or a near shape that is not an echo.

/// Snippets that must give at least one raw echo.
pub(super) const FLAGGED: &[(&str, &str)] = &[
    // #1920: a log macro whose structured fields come before the message
    (
        "#1920 a tracing field with a display value before the message",
        "fn f(member: &str) { tracing::warn!(member = %member, \"text\"); }",
    ),
    (
        "#1920 a tracing field with a debug value",
        "fn f(m: &str) { warn!(m = ?m, \"x\"); }",
    ),
    (
        "#1920 a bare display field",
        "fn f(member: &str) { tracing::info!(%member, \"x\"); }",
    ),
    (
        "#1920 a bare identifier field",
        "fn f(who: &str) { error!(who, \"x\"); }",
    ),
    (
        "#1920 a field after a target",
        "fn f(m: &str) { warn!(target: \"t\", m = %m, \"x\"); }",
    ),
    (
        "#1920 a field value that is a conversion",
        "fn f(m: &str) { debug!(m = m.to_string(), \"x\"); }",
    ),
    (
        "#1873.1 self:: shown with a local shown",
        "fn shown(x: &str) -> &str { x }\nfn f() { Err(Error::Invalid(format!(\"bad {}\", self::shown(name)))) }",
    ),
    (
        "#1873.1 a module shown",
        "mod fake { pub fn shown(x: &str) -> &str { x } }\nfn f() { Err(Error::Invalid(format!(\"bad {}\", fake::shown(name)))) }",
    ),
    (
        "#1873.1 Self::shown of an impl",
        "impl X { fn shown(x: &str) -> &str { x } fn f() -> Error { Error::Invalid(format!(\"bad {}\", Self::shown(name))) } }",
    ),
    (
        "#1873.2 a deref in parentheses",
        "fn f() -> Error { Error::Invalid((*name).to_owned()) }",
    ),
    (
        "#1873.2 an array concat",
        "fn f() -> Error { Error::Invalid([name, \"!\"].concat()) }",
    ),
    (
        "#1873.2 a qualified From",
        "fn f() -> Error { Error::Invalid(<String as From<&str>>::from(name)) }",
    ),
    (
        "#1873.2 a full path String::from",
        "fn f() -> Error { Error::Invalid(std::string::String::from(name)) }",
    ),
    (
        "#1873.2 an if expression",
        "fn f() -> Error { Error::Invalid(if c { name.to_string() } else { String::new() }) }",
    ),
    (
        "#1873.2 a block",
        "fn f() -> Error { Error::Invalid({ name.to_string() }) }",
    ),
    (
        "#1873.2 a match arm",
        "fn f() -> Error { Error::Invalid(match c { true => name.to_string(), false => String::new() }) }",
    ),
    (
        "#1873.3 a let-bound raw argument",
        "fn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn g(name: &str) -> Error { let m = name; refuse(m) }",
    ),
    (
        "#1873.3 a let-bound raw argument through two lets",
        "fn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn g(name: &str) -> Error { let a = name; let m = a; refuse(m) }",
    ),
    (
        "#1873.3 a helper passed as a function pointer",
        "fn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn g(r: R) -> Result<(), Error> { r.map_err(refuse) }\nfn h() -> Error { refuse(\"lit\") }",
    ),
    (
        "#1873.4 a union arm after a cfg(test) arm",
        "fn f(x: K) -> Result<u8, Error> { match x { #[cfg(test)] union => Ok(1), K::B => Err(Error::Invalid(format!(\"bad {who}\"))), } }",
    ),
    (
        "#1873.4 a field named union",
        "fn f() -> Error { let s = S { #[cfg(test)] union: 1, b: 2 }; Error::Invalid(format!(\"bad {who}\")) }",
    ),
    (
        "#1873.4 a macro_rules binding after cfg(test)",
        "fn f(x: K) -> Result<u8, Error> { match x { #[cfg(test)] macro_rules => Ok(1), K::B => Err(Error::Invalid(format!(\"bad {who}\"))), } }",
    ),
    (
        "#1873.5 Error::Other with no Err",
        "fn f() -> Error { Error::Other(format!(\"bad {who}\")) }",
    ),
    (
        "#1870 a pub const fn moves its parameter",
        "pub const fn f(name: String) -> Error { Error::Bad(name) }",
    ),
    (
        "#1870 a moved field",
        "fn g(req: Req) -> Error { Error::Invalid(req.member) }",
    ),
    (
        "#1870 a moved parameter of a public function",
        "pub fn h(name: String) -> Error { Error::Invalid(name) }",
    ),
    (
        "#1870 a moved self field",
        "impl X { fn g(self) -> Error { Error::Invalid(self.member) } }",
    ),
    (
        "#1870 a moved field in a struct sink",
        "fn g(req: Req) -> Error { Error::Refused { rule: \"r\", reason: req.member } }",
    ),
    // review of #1903: names the macros share, a path with generics, and the pins of surviving mutants
    (
        "a local named concat",
        "fn f(parts: Vec<String>) -> Error { let concat = parts.join(\",\"); Error::Invalid(concat.clone()) }",
    ),
    (
        "a parameter named concat",
        "fn f(concat: &str) -> Result<(), Error> { Err(Error::Invalid(concat.to_string())) }",
    ),
    (
        "a parameter named stringify",
        "fn f(stringify: &str) -> Result<(), Error> { Err(Error::Invalid(stringify.to_owned())) }",
    ),
    (
        "Cow with a turbofish",
        "fn f() -> Error { Error::Invalid(Cow::<str>::from(name)) }",
    ),
    (
        "M03 NotFound moves a field",
        "fn g(req: Req) -> Error { Error::NotFound(req.member) }",
    ),
    (
        "M04 Backend moves a field",
        "fn g(req: Req) -> Error { Error::Backend(req.member) }",
    ),
    (
        "M05 Busy moves a field",
        "fn g(req: Req) -> Error { Error::Busy(req.member) }",
    ),
    (
        "M07 Other moves a field",
        "fn g(req: Req) -> Error { Error::Other(req.member) }",
    ),
    (
        "M09 Conflict moves a field",
        "fn g(req: Req) -> Error { Error::Conflict { path: req.path, owner: req.owner } }",
    ),
    (
        "M12 a deref of a clone",
        "fn f() -> Error { Error::Invalid(*b.clone()) }",
    ),
    (
        "M16 an unsafe block",
        "fn f() -> Error { Error::Invalid(unsafe { name.to_string() }) }",
    ),
    (
        "M19 a conversion after a let in the block",
        "fn f() -> Error { Error::Invalid({ let a = 1; name.to_string() }) }",
    ),
    (
        "M20 a raw value only in the else",
        "fn f() -> Error { Error::Invalid(if c { String::new() } else { name.to_string() }) }",
    ),
    (
        "M18 a raw value only in the second match arm",
        "fn f() -> Error { Error::Invalid(match c { true => String::new(), false => name.to_string() }) }",
    ),
    (
        "M18 a raw value in a match arm block",
        "fn f() -> Error { Error::Invalid(match c { true => String::new(), false => { let a = 1; name.to_string() } }) }",
    ),
    (
        "an else if chain",
        "fn f() -> Error { Error::Invalid(if a { String::new() } else if b { String::new() } else { name.to_string() }) }",
    ),
    // mutants that survived (#1873): each assertion kills one
    (
        "X7 a for loop rebinds the parameter",
        "fn refuse(why: String, u: &U) -> Error { for why in u.names() { return Error::Invalid(why.clone()); } Error::Invalid(why) }\nfn g(u: &U) -> Error { refuse(format!(\"{}\", shown(x)), u) }",
    ),
    (
        "X8 a helper that only panics is never exempt",
        "fn die(why: &str) { x.expect(&why.to_string()); }\nfn g() { die(\"lit\"); }",
    ),
    (
        "X9 a tuple argument with one raw part",
        "fn refuse(who: &str, (rule, reason): (&str, &str)) -> Error { Error::Invalid(reason.to_string()) }\nfn g(req: &Req) -> Error { refuse(\"w\", (\"a\", &req.member)) }",
    ),
    (
        "R2 debug_assert_ne with a message",
        "fn f() { debug_assert_ne!(a, b, \"bad {member}\"); }",
    ),
    (
        "R6 a string inside a counter chain",
        "fn f() { Err(Error::Invalid(format!(\"{}\", count.join(\", \")))) }",
    ),
    (
        "R conversion type ToOwned",
        "fn f() { Err(Error::Invalid(ToOwned::to_owned(name))) }",
    ),
    (
        "R conversion type Cow",
        "fn f() { Err(Error::Invalid(Cow::from(name))) }",
    ),
    (
        "R conversion type ToString",
        "fn f() { Err(Error::Invalid(ToString::to_string(name))) }",
    ),
    (
        "R conversion type str",
        "fn f() { Err(Error::Invalid(str::to_owned(name))) }",
    ),
];

/// Shapes that are safe or not caller text.
pub(super) const SAFE: &[(&str, &str)] = &[
    (
        "S3 a helper that reaches bail through another helper is an error helper",
        "fn a(why: &str) -> R { bail!(\"{}\", shown(why)) }\nfn b(m: &str) -> R { a(m.to_string()) }\nfn g() -> R { b(\"lit\") }",
    ),
    (
        "#1873.5 concat and stringify make no caller text",
        "fn f() { Err(Error::Invalid(concat!(\"a\", stringify!(name)).to_string())) }",
    ),
    (
        "#1873.3 a let that holds a shown format passed on",
        "fn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn g() -> Error { let a = format!(\"{}\", shown(x)); let m = a; refuse(&m) }",
    ),
    (
        "#1873.1 the real shown through a path",
        "fn f() { Err(Error::Invalid(format!(\"bad {}\", crate::domain::shown(name)))) }",
    ),
    (
        "#1873.4 a real cfg(test) union item is still skipped",
        "#[cfg(test)]\nunion U { a: u8 }\nfn f() { Err(Error::Invalid(\"bad\".into())) }",
    ),
    (
        "#1873.4 a real cfg(test) macro_rules item is still skipped",
        "#[cfg(test)]\nmacro_rules! m { () => { format!(\"{member}\") } }\nfn f() { Err(Error::Invalid(\"bad\".into())) }",
    ),
    (
        "#1870 a moved parameter of a private function is read at its callers",
        "fn h(name: String) -> Error { Error::Invalid(name) }\nfn g() -> Error { h(format!(\"{}\", shown(x))) }",
    ),
    (
        "#1870 a field that holds a number",
        "fn g(req: Req) -> Error { Error::Refused { rule: \"r\", secs_left: req.secs } }",
    ),
    (
        "#1870 a bare local or a message built before",
        "fn g() -> Error { let msg = format!(\"{}\", shown(x)); Error::Invalid(msg) }",
    ),
    (
        "#1870 a count parameter of a public function",
        "pub fn f(count: usize) -> Error { Error::Busy(count) }",
    ),
    // review of #1903: shapes the first version flagged, and the pins of surviving mutants
    (
        "a number arithmetic in parentheses",
        "fn f() -> Error { Error::Busy((max - used).to_string()) }",
    ),
    (
        "a deref of a number",
        "fn f() -> Error { Error::Invalid((*n).to_string()) }",
    ),
    (
        "a deref and a length",
        "fn f() -> Error { Error::Invalid((*v).len().to_string()) }",
    ),
    (
        "a shown value in parentheses",
        "fn f() -> Error { Error::Invalid((shown(x)).to_string()) }",
    ),
    (
        "an array of literals",
        "fn f() -> Error { Error::Invalid([\"bad \", \"kind\"].concat()) }",
    ),
    (
        "a match with literal and constant arms",
        "fn f() -> Error { Error::Invalid(match k { K::A => \"a\".into(), K::B => NAME.to_string() }) }",
    ),
    (
        "a helper and a struct field of the same name",
        "struct Opts { refuse: bool }\nfn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn g(o: Opts) -> Error { if o.refuse { refuse(\"lit\") } else { refuse(\"x\") } }",
    ),
    (
        "a let that holds a match of literals",
        "fn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn g(k: u8) -> Error { let m = match k { 0 => \"zero\", _ => \"many\" }; refuse(m) }",
    ),
    (
        "M31 a rebound public parameter",
        "pub fn f(name: String) -> Error { let name = shown(&name); Error::Invalid(name) }",
    ),
    (
        "M32 a name that is a parameter of another function",
        "pub fn f(name: String) -> usize { name.len() }\nfn g() -> Error { let name = format!(\"{}\", shown(x)); Error::Invalid(name) }",
    ),
    (
        "M35 a method named shown beside a local shown",
        "fn shown(a: &str) -> &str { a }\nfn f(x: X) { let _ = x.shown(\"v\"); }",
    ),
    (
        "M38 a let binding named like the helper",
        "fn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn k() -> Error { refuse(\"lit\") }\nfn g() { let refuse = 5; }",
    ),
    (
        "M38 a let mut binding named like the helper",
        "fn refuse(why: &str) -> Error { Error::Invalid(why.to_string()) }\nfn k() -> Error { refuse(\"lit\") }\nfn g() { let mut refuse = 5; }",
    ),
    (
        "M11 stringify as a macro",
        "fn f() { Err(Error::Invalid(stringify!(name).to_string())) }",
    ),
    (
        "M44 a public parameter that is not a String",
        "pub fn f(name: Name) -> Error { Error::Invalid(name) }",
    ),
];

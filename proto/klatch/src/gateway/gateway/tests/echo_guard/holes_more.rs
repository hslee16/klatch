//! The self-test sources for the holes of the review of #1871 (#1873) and the moved values of #1870: each is valid
//! Rust that echoes a raw value into error text, or a near shape that is not an echo.

/// Snippets that must give at least one raw echo.
pub(super) const FLAGGED: &[(&str, &str)] = &[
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
];

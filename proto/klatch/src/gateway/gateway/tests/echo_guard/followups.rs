//! The self-test sources for the follow-ups of #1903: a value converted in a let and moved on (#1910), a constant root in
//! a branch and a parenthesised or array root (#1912), print and tracing macros (#1900), a `&'static str` parameter
//! (#1901), and the pins of the surviving mutants M32, M48 and M49. Each is valid Rust: it echoes a raw value into
//! error text, or it is a near shape that does not.

/// Snippets that must give at least one raw echo.
pub(super) const FLAGGED: &[(&str, &str)] = &[
    // #1910: the conversion is in a let, the sink holds the name
    (
        "#1910 a let-bound to_string moved into a constructor",
        "fn f(member: &str) -> Error { let m = member.to_string(); Error::Invalid(m) }",
    ),
    (
        "#1910 a let-bound to_string passed to a sink helper",
        "fn f(member: &str) -> Error { let m = member.to_string(); invalid(false, m) }",
    ),
    (
        "#1910 a let-bound to_owned passed to a helper that clones it",
        "fn h(m: String) -> Error { Error::Invalid(m.clone()) }\nfn g(member: &str) -> Error { let m = member.to_owned(); h(m) }",
    ),
    (
        "#1910 a let-bound conversion through two lets",
        "fn f(member: &str) -> Error { let a = member.to_string(); let m = a; Error::Invalid(m) }",
    ),
    (
        "#1910 a let-bound conversion that is cloned at the sink",
        "fn f(member: &str) -> Error { let m = member.to_string(); Error::Invalid(m.clone()) }",
    ),
    (
        "#1910 a let with a type annotation",
        "fn f(member: &str) -> Error { let m: String = member.to_string(); Error::Invalid(m) }",
    ),
    (
        "#1910 a let mut",
        "fn f(member: &str) -> Error { let mut m = member.to_string(); m.push('!'); Error::Invalid(m) }",
    ),
    (
        "#1910 a let in an inner block of the function",
        "fn f(member: &str, c: bool) -> Error { if c { let m = member.to_owned(); return Error::Busy(m); } Error::Busy(String::new()) }",
    ),
    (
        "#1910 the let is a conversion again after a safe one",
        "fn f(member: &str) -> Error { let m = shown(member); let m = member.to_string(); Error::Invalid(m) }",
    ),
    (
        "#1910 a let passed to a helper called as a method of self",
        "impl X { fn refuse(&self, why: String) -> Error { Error::Invalid(why.clone()) } fn g(&self, member: &str) -> Error { let m = member.to_string(); self.refuse(m) } }",
    ),
    // #1912.1: a constant root in a branch that mixes a caller value in
    (
        "#1912 a constant method with a caller argument in a match arm",
        "fn f(k: u8, name: &str) -> Error { Error::Invalid(match k { _ => TEMPLATE.replace(\"{}\", name) }) }",
    ),
    (
        "#1912 a constant join of a caller name in an if branch",
        "fn f(c: bool, name: &str) -> Error { Error::Invalid(if c { SEP.join(name) } else { String::new() }) }",
    ),
    (
        "#1912 a constant method chain with a caller argument in a block",
        "fn f(name: &str) -> Error { Error::Invalid({ NAME.trim().replace(\"a\", name) }) }",
    ),
    // #1912.2: a parenthesised or array root of to_string
    (
        "#1912 a parenthesised name to_string",
        "fn f(name: &str) -> Error { Error::Invalid((name).to_string()) }",
    ),
    (
        "#1912 a parenthesised field to_string",
        "fn f(r: &Req) -> Error { Error::Invalid((r.member).to_string()) }",
    ),
    (
        "#1912 a parenthesised trimmed name to_string",
        "fn f(name: &str) -> Error { Error::Invalid((name.trim()).to_string()) }",
    ),
    (
        "#1912 an array element to_string",
        "fn f(name: &str) -> Error { Error::Invalid([name][0].to_string()) }",
    ),
    // #1900: print and tracing macros with a raw name
    (
        "#1900 eprintln",
        "fn f(member: &str) { eprintln!(\"bad {member}\"); }",
    ),
    (
        "#1900 println",
        "fn f(member: &str) { println!(\"bad {}\", member); }",
    ),
    (
        "#1900 eprint",
        "fn f(member: &str) { eprint!(\"bad {member}\"); }",
    ),
    (
        "#1900 print",
        "fn f(member: &str) { print!(\"bad {member}\"); }",
    ),
    (
        "#1900 tracing warn",
        "fn f(member: &str) { tracing::warn!(\"bad {member}\"); }",
    ),
    (
        "#1900 tracing info",
        "fn f(member: &str) { tracing::info!(\"bad {}\", member); }",
    ),
    (
        "#1900 tracing error",
        "fn f(member: &str) { error!(\"bad {member}\"); }",
    ),
    (
        "#1900 tracing debug",
        "fn f(member: &str) { debug!(\"bad {member}\"); }",
    ),
    (
        "#1900 tracing trace",
        "fn f(member: &str) { trace!(\"bad {member}\"); }",
    ),
    // #1901: a parameter that is not 'static is not exempt, and a rebound 'static one is read again
    (
        "#1901 a public &str helper parameter",
        "pub fn refuse(why: &str) -> Error { Error::Invalid(why.into()) }",
    ),
    (
        "#1901 a tuple parameter with a &str part",
        "fn refuse((rule, reason): (&'static str, &str)) -> Error { Error::Refused { rule: rule.into(), reason: reason.into() } }",
    ),
    (
        "#1901 a rebound 'static parameter",
        "fn refuse(why: &'static str, u: &U) -> Error { let why = u.name(); Error::Invalid(why.into()) }",
    ),
    (
        "#1901 a 'static parameter of another function does not exempt",
        "fn a(why: &'static str) -> usize { why.len() }\nfn b(why: &str) -> Error { Error::Invalid(why.into()) }",
    ),
    (
        "#1910 a let passed to a helper by reference",
        "fn h(m: &str) -> Error { Error::Invalid(m.to_string()) }\nfn g(member: &str) -> Error { let m = member.to_string(); h(&m) }",
    ),
    (
        "#1910 a let of a borrowed conversion through two lets",
        "fn h(m: &str) -> Error { Error::Invalid(m.to_string()) }\nfn g(member: &str) -> Error { let a = member.to_string(); let b = &a; h(b) }",
    ),
    (
        "#1901 a nested function with a &str parameter inside one with a 'static one",
        "fn outer(why: &'static str) -> usize { fn inner(why: &str) -> Error { Error::Invalid(why.into()) } why.len() }",
    ),
    // review of #1923: what a 'static parameter is mixed with, shadows of it, and caller text leaked into it
    (
        "#1923 a 'static parameter with a caller argument in replace",
        "pub fn p(reason: &'static str, member: &str) -> Error { Error::Invalid(reason.replace(\"{}\", member)) }",
    ),
    (
        "#1923 a 'static parameter with a caller argument in replacen",
        "pub fn p(why: &'static str, member: &str) -> Error { Error::Invalid(why.replacen(\"{}\", member, 1)) }",
    ),
    (
        "#1923 a 'static parameter chained with caller chars",
        "pub fn p(why: &'static str, member: &str) -> Error { Error::Refused { rule: \"r\".into(), reason: why.chars().chain(member.chars()).collect() } }",
    ),
    (
        "#1923 a closure parameter hides the 'static one",
        "pub fn p(why: &'static str, names: &[String]) -> Vec<Error> { names.iter().map(|why| Error::Invalid(why.clone())).collect() }",
    ),
    (
        "#1923 a typed closure parameter hides the 'static one",
        "pub fn p(why: &'static str, names: &[String]) -> Vec<Error> { names.iter().map(|why: &String| Error::Invalid(why.clone())).collect() }",
    ),
    (
        "#1923 an assignment to a 'static parameter",
        "pub fn p(mut why: &'static str, member: String) -> Error { why = member.leak(); Error::Invalid(why.into()) }",
    ),
    (
        "#1923 caller text leaked through Box::leak into a 'static parameter",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g(member: &str) -> Error { h(Box::leak(member.to_string().into_boxed_str())) }",
    ),
    (
        "#1923 caller text leaked through str leak into a 'static parameter",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g(member: String) -> Error { h(member.leak()) }",
    ),
    (
        "#1923 caller text leaked through a let into a 'static parameter",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g(member: String) -> Error { let w = member.leak(); h(w) }",
    ),
    (
        "#1923 a closure parameter after a comma hides the 'static one",
        "pub fn p(why: &'static str, names: &[String]) -> Option<Error> { names.iter().fold(None, |_, why| Some(Error::Invalid(why.clone()))) }",
    ),
    (
        "#1923 a closure parameter after an equals sign hides the 'static one",
        "pub fn p(why: &'static str) -> Error { let f = |why: &String| Error::Invalid(why.clone()); f(&String::new()) }",
    ),
    (
        "#1923 a move closure parameter hides the 'static one",
        "pub fn p(why: &'static str) -> Error { let f = move |why: &String| Error::Invalid(why.clone()); f(&String::new()) }",
    ),
    (
        "#1923 fail closed: a mut 'static parameter reassigned a literal",
        "fn refuse(mut why: &'static str, c: bool) -> Error { if c { why = \"other\"; } Error::Invalid(why.to_string()) }",
    ),
    (
        "#1923 fail closed: a 'static parameter assigned a literal",
        "pub fn p(mut why: &'static str, c: bool) -> Error { if c { why = \"other\"; } Error::Invalid(why.into()) }",
    ),
    (
        "#1923 fail closed: a comparison of the 'static parameter",
        "pub fn p(why: &'static str) -> Error { if why == \"x\" { return Error::Invalid(why.into()); } Error::Invalid(why.into()) }",
    ),
    (
        "#1923 fail closed: a closure that reads the 'static parameter",
        "pub fn p(why: &'static str, names: &[String]) -> Error { let n = names.iter().map(|x| why.len() + x.len()).count(); Error::Invalid(why.into()) }",
    ),
    // review 2 of #1923: the structural cases
    (
        "#1923b a turbofish hides the call arguments of a 'static parameter",
        "pub fn p(why: &'static str, member: &str) -> Error { Error::Invalid(why.replace::<&str>(\"{}\", member)) }",
    ),
    (
        "#1923b a turbofish hides the call arguments of a constant",
        "fn f(c: bool, name: &str) -> Error { Error::Invalid(if c { TEMPLATE.replace::<&str>(\"{}\", name) } else { String::new() }) }",
    ),
    (
        "#1923b a turbofish with an arrow in a constant branch",
        "fn f(c: bool, make: fn() -> String) -> Error { Error::Invalid(if c { FLAG.then::<String, fn() -> String>(make).unwrap_or_default() } else { String::new() }) }",
    ),
    (
        "#1923b a closure parameter after return hides the 'static one",
        "pub fn p(why: &'static str) -> impl Fn(&str) -> Error { return |why: &str| Error::Invalid(why.to_string()); }",
    ),
    (
        "#1923b a closure parameter as the tail hides the 'static one",
        "pub fn p(why: &'static str) -> impl Fn(&str) -> Error { |why: &str| Error::Invalid(why.to_string()) }",
    ),
    (
        "#1923b a closure parameter after a match arrow hides the 'static one",
        "pub fn p(why: &'static str, k: u8) -> Error { let f: fn(&str) -> Error = match k { _ => |why: &str| Error::Invalid(why.to_string()) }; f(\"\") }",
    ),
    (
        "#1923b an if let binding hides the 'static one",
        "pub fn p(why: &'static str, o: Option<String>) -> Error { if let Some(why) = o { return Error::Invalid(why.clone()); } Error::Invalid(why.into()) }",
    ),
    (
        "#1923b a match arm binding hides the 'static one",
        "pub fn p(why: &'static str, o: String) -> Error { match o { why => Error::Invalid(why.clone()) } }",
    ),
    (
        "#1923b laundering caller text through a function returning 'static",
        "fn launder(s: String) -> &'static str { s.leak() }\nfn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g(member: &str) -> Error { h(launder(member.to_string())) }",
    ),
    (
        "#1923b transmuting caller text into a 'static argument",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g(member: &str) -> Error { h(unsafe { std::mem::transmute::<&str, &'static str>(member) }) }",
    ),
    (
        "#1923b a variable passed to a 'static parameter",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g(w: &'static str, k: u8) -> Error { let x = if k == 0 { w } else { \"b\" }; h(x) }",
    ),
    (
        "#1923b a tuple variable passed to 'static parameters",
        "fn refuse(who: &str, (rule, reason): (&'static str, &'static str)) -> Error { Error::Refused { rule: rule.into(), reason: reason.into() } }\nfn g(r: (&'static str, &'static str)) -> Error { refuse(\"w\", r) }",
    ),
    (
        "#1923b a tuple with a computed part passed to 'static parameters",
        "fn refuse(who: &str, (rule, reason): (&'static str, &'static str)) -> Error { Error::Refused { rule: rule.into(), reason: reason.into() } }\nfn g(m: String) -> Error { refuse(\"w\", (\"a\", m.leak())) }",
    ),
    (
        "#1923b a &mut write to the 'static parameter",
        "pub fn p(mut why: &'static str, member: String) -> Error { let r = &mut why; *r = member.leak(); Error::Invalid(why.into()) }",
    ),
    (
        "#1923b a mem replace of the 'static parameter",
        "pub fn p(mut why: &'static str, member: String) -> Error { std::mem::replace(&mut why, member.leak()); Error::Invalid(why.into()) }",
    ),
    (
        "#1923b a destructuring assignment to the 'static parameter",
        "pub fn p(mut why: &'static str, member: String) -> Error { let mut n = 0; (why, n) = (member.leak(), 0); Error::Invalid(why.into()) }",
    ),
    (
        "#1923b a shorthand struct pattern binds the name again",
        "pub fn p(why: &'static str, c: Cfg) -> Error { let Cfg { leak: why } = c; Error::Invalid(why.to_string()) }",
    ),
    (
        "#1923b a typed closure parameter after a comma hides the 'static one",
        "pub fn p(why: &'static str, names: &[String]) -> Option<Error> { names.iter().fold(None, |_acc: Option<Error>, why: &String| Some(Error::Invalid(why.clone()))) }",
    ),
    (
        "#1923b typed closure parameters inside a block hide the 'static one",
        "pub fn p(why: &'static str) -> Error { let f = |a: u8, why: &str| Error::Invalid(why.to_string()); f(0, \"\") }",
    ),
    (
        "#1923b a nested function parameter named like the 'static one revokes it",
        "pub fn p(why: &'static str) -> Error { fn inner(a: u8, why: &str) -> u8 { a } Error::Invalid(why.into()) }",
    ),
    (
        "#1923c a non-root use of the 'static parameter in a sink revokes it",
        "fn wrap(a: &str, b: &str) -> String { format!(\"{}\", shown(a)) + b }\npub fn p(why: &'static str, member: &str) -> Error { let _a = Error::Invalid(why.into()); Error::Busy(wrap(why, member)) }",
    ),
    (
        "#1923c a module path named like the 'static parameter is no label",
        "mod why { pub fn f() {} }\npub fn p(why: &'static str) -> Error { let _a = Error::Invalid(why.into()); { why::f() } Error::Busy(String::new()) }",
    ),
    (
        "#1923c a typed let binds the name again",
        "pub fn p(why: &'static str, u: &U) -> Error { let _a = Error::Invalid(why.into()); let why: &str = u.name(); Error::Busy(why.into()) }",
    ),
    (
        "#1923c an assigned 'static parameter passed on",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\npub fn p(mut why: &'static str, member: String) -> Error { why = member.leak(); h(why) }",
    ),
    (
        "#1923c a closure with a struct pattern before the typed parameter",
        "pub fn p(why: &'static str) -> Error { let f = |Cfg { leak }, why: bool| leak; f(Cfg { leak: true }, false); Error::Invalid(why.into()) }",
    ),
    (
        "#1923c a nested generic turbofish hides a caller value in a constant branch",
        "fn f(c: bool, name: Vec<char>) -> Error { Error::Invalid(if c { TEMPLATE.chars().chain::<Vec<char>>(name).collect() } else { String::new() }) }",
    ),
    // M48 and M49: the item after a cfg(test) union or macro_rules is still read
    (
        "M48 the item after a cfg(test) union is read",
        "#[cfg(test)]\nunion U { a: u8 }\nfn f(who: &str) -> Error { Error::Invalid(format!(\"bad {who}\")) }",
    ),
    (
        "M49 the item after a cfg(test) macro_rules is read",
        "#[cfg(test)]\nmacro_rules! m { () => { 1 } }\nfn f(who: &str) -> Error { Error::Invalid(format!(\"bad {who}\")) }",
    ),
];

/// Shapes that are safe or not caller text.
pub(super) const SAFE: &[(&str, &str)] = &[
    (
        "#1910 a let that holds a shown value",
        "fn f(member: &str) -> Error { let m = shown(member); Error::Invalid(m) }",
    ),
    (
        "#1910 a let that is converted again after a shown one",
        "fn f(member: &str) -> Error { let m = member.to_string(); let m = shown(&m); Error::Invalid(m) }",
    ),
    (
        "#1910 a let that holds a counter",
        "fn f(count: usize) -> Error { let n = count.to_string(); Error::Busy(n) }",
    ),
    (
        "#1910 a conversion in another function with the same let name",
        "fn a(member: &str) -> usize { let m = member.to_string(); m.len() }\nfn f() -> Error { let m = format!(\"{}\", shown(\"x\")); Error::Invalid(m) }",
    ),
    (
        "#1910 a let that holds a literal",
        "fn f() -> Error { let m = \"lit\".to_string(); Error::Invalid(m) }",
    ),
    (
        "#1910 a let that is not read by a sink",
        "fn f(member: &str) -> usize { let m = member.to_string(); m.len() }",
    ),
    (
        "#1910 a let of a conversion passed to a method of another value is not read",
        "fn refuse(why: String) -> Error { Error::Invalid(why.clone()) }\nfn g(b: B, member: &str) -> Error { let m = member.to_string(); b.refuse(m) }",
    ),
    (
        "#1910 an underscore pattern is no let of a name",
        "fn f(t: T, r: R) -> Result<(), Error> { let _ = t.join(); match r { Err(_) => Err(Error::Backend(\"x\".into())), Ok(()) => Ok(()) } }",
    ),
    (
        "#1912 a constant method with safe arguments in a branch",
        "fn f(c: bool) -> Error { Error::Invalid(if c { NAME.repeat(2) } else { String::new() }) }",
    ),
    (
        "#1912 a constant chain of literals in a match arm",
        "fn f(k: u8) -> Error { Error::Invalid(match k { _ => TEMPLATE.replace(\"{}\", \"x\") }) }",
    ),
    (
        "#1912 a parenthesised number to_string",
        "fn f(count: usize) -> Error { Error::Busy((count).to_string()) }",
    ),
    (
        "#1900 a print of a shown value",
        "fn f(member: &str) { eprintln!(\"bad {}\", shown(member)); }",
    ),
    (
        "#1900 a print of a counter and a literal",
        "fn f(count: usize) { println!(\"{count} rows\"); tracing::info!(\"{} rows\", count); }",
    ),
    (
        "#1900 a print with no placeholder",
        "fn f() { eprintln!(\"no placeholder\"); }",
    ),
    (
        "#1901 a 'static str parameter",
        "fn refuse(why: &'static str) -> Error { Error::Refused { rule: \"credential\".into(), reason: why.into() } }",
    ),
    (
        "#1901 a public 'static str parameter",
        "pub fn refuse(why: &'static str) -> Error { Error::Invalid(why.to_string()) }",
    ),
    (
        "#1901 a tuple of 'static str parameters",
        "fn refuse(who: &str, (rule, reason): (&'static str, &'static str)) -> Error { Error::Refused { rule: rule.into(), reason: reason.into() } }",
    ),
    (
        "#1910 a conversion of a helper parameter that its callers show",
        "fn refuse(why: &str, c: bool) -> Error { let w = why.to_string(); if c { Error::Busy(shown(why)) } else { Error::Invalid(w) } }\nfn g(x: &str) -> Error { refuse(&format!(\"{}\", shown(x)), true) }",
    ),
    (
        "#1910 a let of the same name in an earlier function",
        "fn a(member: &str) -> usize { let m = member.to_string(); m.len() }\nfn f(m: String) -> Error { Error::Invalid(m) }",
    ),
    (
        "#1923 a 'static parameter with a literal argument in replace",
        "pub fn p(why: &'static str) -> Error { Error::Invalid(why.replace(\"{}\", \"x\")) }",
    ),
    (
        "#1923b a literal argument to a 'static parameter",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g() -> Error { h(\"lit\") }",
    ),
    (
        "#1923b a constant argument to a 'static parameter",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g() -> Error { h(NAME) }",
    ),
    (
        "#1923b a 'static parameter passed on to a 'static parameter",
        "fn h(why: &'static str) -> Error { Error::Invalid(why.into()) }\nfn g(a: &'static str) -> Error { h(a) }",
    ),
    (
        "#1923b a literal tuple passed to 'static parameters",
        "fn refuse(who: &str, (rule, reason): (&'static str, &'static str)) -> Error { Error::Refused { rule: rule.into(), reason: reason.into() } }\nfn g() -> Error { refuse(\"w\", (\"a\", NAME)) }",
    ),
    (
        "#1923b a 'static parameter that no sink reads takes any 'static value",
        "fn plan(label: &'static str) -> usize { label.len() }\nfn g(x: &'static str) -> usize { plan(x) }",
    ),
    (
        "#1923b a field named leak is no call of leak",
        "pub fn f(r: &Cfg) -> Result<(), bool> { Err(r.leak) }",
    ),
    (
        "#1923b a struct field label named like the parameter",
        "pub fn p(why: &'static str) -> Error { Error::Refused { rule: \"r\".into(), reason: why.into() } }",
    ),
    (
        "#1923b a field label after a call field is a label",
        "fn make(_: u8) -> &'static str { \"m\" }\npub fn p(reason: &'static str) -> Error { Error::Refused { rule: make(1).into(), reason: reason.into() } }",
    ),
    (
        "#1923b a function called with a 'static value that no sink reads",
        "fn plan(label: &'static str) -> usize { label.len() }\nfn name() -> &'static str { \"n\" }\nfn g() -> usize { plan(name()) }",
    ),
    (
        "#1923c a reference to the 'static parameter passed to a sink helper",
        "fn refuse(w: &str) -> Error { Error::Invalid(shown(w)) }\npub fn p(why: &'static str) -> Error { let _a = Error::Invalid(why.into()); refuse(&why) }",
    ),
    (
        "#1923c a sink helper that reads a number beside a 'static parameter",
        "fn refuse(count: usize, why: &'static str) -> Error { let _a = invalid(false, count.to_string()); Error::Invalid(why.into()) }\nfn g(n: usize) -> Error { refuse(n, \"lit\") }",
    ),
    (
        "M44 a function call in parentheses is not a value",
        "fn len_of(s: &str) -> usize { s.len() }\nfn f(who: &str) -> Error { Error::Invalid((len_of(who)).to_string()) }",
    ),
    (
        "M44 a path call in parentheses is not a value",
        "struct Y;\nimpl Y { fn f(who: &str) -> Error { Error::Invalid((Self::len_of(who)).to_string()) } fn len_of(s: &str) -> usize { s.len() } }",
    ),
    (
        "M32 a private String parameter beside a public one of the same name",
        "pub fn f(name: String) -> usize { name.len() }\nfn g(name: String) -> Error { Error::Invalid(name) }\nfn k() -> Error { g(format!(\"{}\", shown(\"x\"))) }",
    ),
    (
        "M48 a cfg(test) union is skipped",
        "#[cfg(test)]\nunion U { a: u8, b: [u8; { fn f(who: &str) -> Error { Error::Invalid(format!(\"bad {who}\")) } 1 }] }\nfn g() -> Error { Error::Invalid(\"bad\".into()) }",
    ),
    (
        "M49 the echo in a cfg(test) macro_rules is skipped",
        "#[cfg(test)]\nmacro_rules! m { () => { Error::Invalid(format!(\"{member}\")) } }\nfn f() -> Error { Error::Invalid(\"bad\".into()) }",
    ),
];

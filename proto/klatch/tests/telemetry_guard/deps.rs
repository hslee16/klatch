//! The dependency renames of a Cargo manifest (#1868): `web = { package = "ureq", .. }` makes `dep:web`, `web` and `web/x`
//! in a feature turn on `ureq`, so the feature check must know every name a crate goes by. A rename written in a way this
//! reader does not follow is reported, never skipped. The reader follows TOML's own grammar for keys, strings (basic,
//! literal and triple-quoted), inline tables and headers (#1895), so a spelling cargo accepts is read as cargo reads it.

use std::collections::BTreeMap;

/// What the reader keeps of a TOML value.
enum Val {
    /// A string; `None` when it holds an escape this reader does not decode.
    Str(Option<String>),
    /// An inline table: each entry's dotted key and value.
    Table(Vec<(Vec<String>, Val)>),
    Other,
}

/// A cursor over one line of a manifest.
struct Reader {
    chars: Vec<char>,
    at: usize,
}

impl Reader {
    fn new(text: &str) -> Self {
        Reader {
            chars: text.chars().collect(),
            at: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.chars.get(self.at + i) == Some(&c))
    }

    fn blanks(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.at += 1;
        }
    }

    /// Blanks, line ends and comments between the parts of a value (TOML 1.1 lets an inline table or array span lines).
    fn value_blanks(&mut self) {
        loop {
            self.blanks();
            match self.peek() {
                Some('\n' | '\r') => self.at += 1,
                Some('#') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                _ => break,
            }
        }
    }

    /// Whether the text is used up (after the blanks, line ends and comments of a value).
    fn finished(&mut self) -> bool {
        self.value_blanks();
        self.at >= self.chars.len()
    }

    /// Whether only blanks and a comment are left.
    fn done(&mut self) -> bool {
        self.blanks();
        matches!(self.peek(), None | Some('#'))
    }

    /// Skips blanks and the character `c`.
    fn eat(&mut self, c: char) -> Result<(), ()> {
        self.blanks();
        if self.peek() == Some(c) {
            self.at += 1;
            Ok(())
        } else {
            Err(())
        }
    }

    /// A string at the cursor, in any of the four forms, and whether a basic string held an escape (which is dropped, not
    /// decoded).
    fn string(&mut self) -> Result<(String, bool), ()> {
        let quote = self.peek().filter(|c| *c == '"' || *c == '\'').ok_or(())?;
        let triple: String = std::iter::repeat_n(quote, 3).collect();
        let closing = if self.starts_with(&triple) {
            self.at += 3;
            triple
        } else {
            self.at += 1;
            quote.to_string()
        };
        if closing.len() == 3 && self.peek() == Some('\n') {
            self.at += 1;
        }
        let mut out = String::new();
        let mut escaped = false;
        while !self.starts_with(&closing) {
            let c = self.peek().ok_or(())?;
            self.at += 1;
            if c == '\\' && quote == '"' {
                escaped = true;
                self.at += 1;
            } else {
                out.push(c);
            }
        }
        self.at += closing.chars().count();
        Ok((out, escaped))
    }

    /// One key: bare (letters, digits, `-`, `_`) or a quoted string without an escape; never empty.
    fn key(&mut self) -> Result<String, ()> {
        let text = if matches!(self.peek(), Some('"' | '\'')) {
            if self.starts_with("\"\"\"") || self.starts_with("'''") {
                return Err(());
            }
            let (key, escaped) = self.string()?;
            (!escaped).then_some(key)
        } else {
            let start = self.at;
            while self
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                self.at += 1;
            }
            Some(self.chars[start..self.at].iter().collect())
        };
        text.filter(|k: &String| !k.is_empty()).ok_or(())
    }

    /// A dotted key: keys joined by `.`, blanks allowed around each dot.
    fn path(&mut self) -> Result<Vec<String>, ()> {
        let mut out = Vec::new();
        loop {
            self.blanks();
            out.push(self.key()?);
            self.blanks();
            if self.peek() == Some('.') {
                self.at += 1;
            } else {
                return Ok(out);
            }
        }
    }

    /// The items of a `{..}` or `[..]` after its opening character, up to `close`: `item` reads one.
    fn items<T>(
        &mut self,
        close: char,
        mut item: impl FnMut(&mut Self) -> Result<T, ()>,
    ) -> Result<Vec<T>, ()> {
        let mut out = Vec::new();
        loop {
            self.value_blanks();
            if self.peek() == Some(close) {
                self.at += 1;
                return Ok(out);
            }
            out.push(item(self)?);
            self.value_blanks();
            match self.peek() {
                Some(',') => self.at += 1,
                Some(c) if c == close => {}
                _ => return Err(()),
            }
        }
    }

    fn value(&mut self) -> Result<Val, ()> {
        self.value_blanks();
        match self.peek().ok_or(())? {
            '"' | '\'' => {
                let (text, escaped) = self.string()?;
                Ok(Val::Str((!escaped).then_some(text)))
            }
            '{' => {
                self.at += 1;
                let entries = self.items('}', |r| {
                    let key = r.path()?;
                    r.eat('=')?;
                    Ok((key, r.value()?))
                })?;
                Ok(Val::Table(entries))
            }
            '[' => {
                self.at += 1;
                self.items(']', |r| r.value())?;
                Ok(Val::Other)
            }
            _ => {
                let start = self.at;
                while self.peek().is_some_and(|c| !",}] \t\r\n#".contains(c)) {
                    self.at += 1;
                }
                (self.at > start).then_some(Val::Other).ok_or(())
            }
        }
    }
}

/// The table a header line opens: its dotted name, or `Unreadable`.
enum Header {
    Path(Vec<String>),
    Unreadable,
}

fn read_header(line: &str) -> Header {
    let mut reader = Reader::new(line);
    let depth = if line.starts_with("[[") { 2 } else { 1 };
    reader.at = depth;
    let path = reader.path();
    let closed = (0..depth).all(|_| reader.eat(']').is_ok());
    match path {
        Ok(path) if closed && reader.done() => Header::Path(path),
        _ => Header::Unreadable,
    }
}

const DEPENDENCIES: &str = "dependencies";

/// Whether a key names a dependencies table: `dependencies`, `dev-dependencies`, `build-dependencies`.
fn is_dependencies(key: &str) -> bool {
    key.ends_with(DEPENDENCIES)
}

type Renames = Vec<(String, String)>;

/// The package a plain string value names; any other value is a form this reader does not follow.
fn package_of(name: &str, value: &Val) -> Result<Renames, ()> {
    match value {
        Val::Str(Some(package)) => Ok(vec![(name.to_string(), package.clone())]),
        _ => Err(()),
    }
}

/// The rename the spec of the dependency `name` makes: its `package` key.
fn rename_of_spec(name: &str, spec: &Val) -> Result<Renames, ()> {
    let Val::Table(entries) = spec else {
        return Ok(vec![]);
    };
    match entries.iter().find(|(key, _)| key == &["package"]) {
        None => Ok(vec![]),
        Some((_, package)) => package_of(name, package),
    }
}

/// The renames the entries of a `dependencies = { .. }` table make.
fn renames_of_entries(entries: &[(Vec<String>, Val)]) -> Result<Renames, ()> {
    let mut out = Vec::new();
    for (key, spec) in entries {
        match key.as_slice() {
            [name] => out.extend(rename_of_spec(name, spec)?),
            [name, field] if field == "package" => out.extend(package_of(name, spec)?),
            _ => {}
        }
    }
    Ok(out)
}

/// Why a statement could not be read: it stops where a value is not finished (more lines may complete it), or it is not
/// something this reader follows.
#[derive(PartialEq)]
enum Fail {
    Incomplete,
    Bad,
}

/// The renames a statement makes (a line, or lines joined for a value that spans them), whatever table it is in and
/// however the dependencies key is spelled (a header, a dotted key, or both); `Err` when it is in a dependencies table in
/// a way this reader does not follow.
fn renames_on(header: &Header, text: &str) -> Result<Renames, Fail> {
    let Header::Path(base) = header else {
        return Err(Fail::Bad);
    };
    let mut reader = Reader::new(text);
    let Ok(key) = reader.path() else {
        let in_dependencies = base.iter().any(|k| is_dependencies(k));
        let hides = text.contains(DEPENDENCIES) || text.starts_with(['"', '\'']);
        return if in_dependencies || hides {
            Err(Fail::Bad)
        } else {
            Ok(vec![])
        };
    };
    let full: Vec<&String> = base.iter().chain(&key).collect();
    let Some(at) = full.iter().position(|k| is_dependencies(k)) else {
        return Ok(vec![]);
    };
    reader.eat('=').map_err(|()| Fail::Bad)?;
    let value = match reader.value() {
        Ok(value) => value,
        Err(()) if reader.finished() => return Err(Fail::Incomplete),
        Err(()) => return Err(Fail::Bad),
    };
    if !reader.done() {
        return Err(Fail::Bad);
    }
    let found = match &full[at + 1..] {
        [] => match &value {
            Val::Table(entries) => renames_of_entries(entries),
            _ => Ok(vec![]),
        },
        [name] => rename_of_spec(name, &value),
        [name, field] if *field == "package" => package_of(name, &value),
        _ => Ok(vec![]),
    };
    found.map_err(|()| Fail::Bad)
}

/// Add the `found` renames to `into`. A name that any table renames to `ureq` stays `ureq`: cargo resolves each table on its
/// own, so a later table, a target table or the workspace giving the same name another crate hides nothing (#1911).
pub fn merge_renames(
    into: &mut BTreeMap<String, String>,
    found: impl IntoIterator<Item = (String, String)>,
) {
    for (name, package) in found {
        let is_ureq = into.get(&name).is_some_and(|p| p == "ureq");
        if !is_ureq || package == "ureq" {
            into.insert(name, package);
        }
    }
}

/// Every dependency rename of the manifest `toml`, from the name used in features to the crate (`package`), and the
/// statements that name a `package` in a dependency table in a way this reader does not follow. A value that does not end
/// on its line (an inline table or array over several lines) is read with the lines that finish it; one that is never
/// finished is reported.
pub fn renames_in(toml: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let mut header = Header::Path(Vec::new());
    let mut renames = BTreeMap::new();
    let mut unread = Vec::new();
    let lines: Vec<&str> = toml.lines().map(str::trim).collect();
    let mut n = 0;
    while n < lines.len() {
        let line = lines[n];
        n += 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            header = read_header(line);
            continue;
        }
        let mut text = line.to_string();
        let mut joined = 0;
        let outcome = loop {
            match renames_on(&header, &text) {
                Err(Fail::Incomplete) if n + joined < lines.len() => {
                    text.push('\n');
                    text.push_str(lines[n + joined]);
                    joined += 1;
                }
                other => break other,
            }
        };
        match outcome {
            Ok(found) => {
                merge_renames(&mut renames, found);
                n += joined;
            }
            // an escape could spell `package` or `dependencies` without writing it; a statement that was left open, or
            // that took more lines and still failed, hides whatever it holds
            Err(fail) => {
                let hides = text.contains("package") || text.contains('\\');
                if fail == Fail::Incomplete || joined > 0 || hides {
                    unread.push(format!("a dependency rename the check cannot read: {line}"));
                }
            }
        }
    }
    (renames, unread)
}

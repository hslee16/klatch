//! The tokenizer of the guard: comments are dropped, a string (plain or raw) is one token whatever it holds, a char
//! literal reads as a number and a lifetime is dropped.

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    Id(String),
    Str(String),
    Num,
    P(char),
}

fn is_id_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The tokens of a source.
pub(super) fn tokenize(src: &str) -> Vec<Tok> {
    let mut lx = Lexer {
        c: src.chars().collect(),
        i: 0,
        out: Vec::new(),
    };
    while lx.i < lx.c.len() {
        lx.step();
    }
    lx.out
}

struct Lexer {
    c: Vec<char>,
    i: usize,
    out: Vec<Tok>,
}

impl Lexer {
    fn at(&self, k: usize) -> Option<char> {
        self.c.get(k).copied()
    }

    fn pair(&self, a: char, b: char) -> bool {
        self.at(self.i) == Some(a) && self.at(self.i + 1) == Some(b)
    }

    /// Advance while `keep` holds for the character at the cursor.
    fn skip_while(&mut self, keep: impl Fn(char) -> bool) {
        while self.i < self.c.len() && keep(self.c[self.i]) {
            self.i += 1;
        }
    }

    /// Read one token (or skip whitespace, a comment or a lifetime) at the cursor.
    fn step(&mut self) {
        if self.skip_trivia() || self.literal() {
            return;
        }
        let ch = self.c[self.i];
        if is_id_start(ch) {
            self.ident();
        } else if ch.is_ascii_digit() {
            self.number();
        } else {
            self.out.push(Tok::P(ch));
            self.i += 1;
        }
    }

    /// Skip whitespace or a comment at the cursor; whether there was one.
    fn skip_trivia(&mut self) -> bool {
        if self.c[self.i].is_whitespace() {
            self.i += 1;
        } else if self.pair('/', '/') {
            self.skip_while(|x| x != '\n');
        } else if self.pair('/', '*') {
            self.block_comment();
        } else {
            return false;
        }
        true
    }

    /// Read a string, a raw string, a char literal or a lifetime at the cursor; whether there was one.
    fn literal(&mut self) -> bool {
        let ch = self.c[self.i];
        if ch == '"' {
            self.string();
        } else if let Some((s, next)) = self.raw_string() {
            self.out.push(Tok::Str(s));
            self.i = next;
        } else if ch == '\'' {
            self.quote();
        } else {
            return false;
        }
        true
    }

    /// How a comment marker at the cursor changes the nesting: `/*` opens, `*/` closes, anything else neither.
    fn comment_marker(&self) -> i32 {
        if self.pair('/', '*') {
            1
        } else if self.pair('*', '/') {
            -1
        } else {
            0
        }
    }

    /// A `/* .. */` comment, nested ones included; an unclosed one runs to the end.
    fn block_comment(&mut self) {
        let mut depth = 0;
        while self.i < self.c.len() {
            let marker = self.comment_marker();
            self.i += if marker == 0 { 1 } else { 2 };
            depth += marker;
            if marker < 0 && depth == 0 {
                return;
            }
        }
    }

    /// A `".."` string; an escape keeps its backslash and the character after it.
    fn string(&mut self) {
        self.i += 1;
        let mut s = String::new();
        while self.i < self.c.len() && self.c[self.i] != '"' {
            if self.c[self.i] == '\\' && self.i + 1 < self.c.len() {
                s.push(self.c[self.i]);
                self.i += 1;
            }
            s.push(self.c[self.i]);
            self.i += 1;
        }
        self.i += 1;
        self.out.push(Tok::Str(s));
    }

    fn raw_string(&self) -> Option<(String, usize)> {
        let ch = self.c[self.i];
        if ch != 'r' && ch != 'b' {
            return None;
        }
        raw_string_at(&self.c, self.i)
    }

    /// A char literal (`'x'`, `'\n'`, `'\u{..}'`) reads as a number; a lifetime (`'a`) is dropped, but
    /// `'static` stays one identifier, `'static`, so a parameter typed `&'static str` can be told from a `&str` (#1901).
    fn quote(&mut self) {
        if self.at(self.i + 1) == Some('\\') {
            self.i += 2;
            self.skip_while(|x| x != '\'');
            self.i += 1;
            self.out.push(Tok::Num);
        } else if self.at(self.i + 2) == Some('\'') {
            self.i += 3;
            self.out.push(Tok::Num);
        } else {
            let st = self.i + 1;
            self.i += 1;
            self.skip_while(is_id_char);
            if self.c[st..self.i].iter().collect::<String>() == "static" {
                self.out.push(Tok::Id("'static".into()));
            }
        }
    }

    fn ident(&mut self) {
        let st = self.i;
        self.skip_while(is_id_char);
        self.out.push(Tok::Id(self.c[st..self.i].iter().collect()));
    }

    /// A number: digits, letters, `_`, and a `.` that a digit follows (`1.5`, not `1..2` nor `x.0.len`).
    fn number(&mut self) {
        while self.i < self.c.len() && self.number_continues() {
            self.i += 1;
        }
        self.out.push(Tok::Num);
    }

    fn number_continues(&self) -> bool {
        let x = self.c[self.i];
        is_id_char(x) || x == '.' && self.at(self.i + 1).is_some_and(|d| d.is_ascii_digit())
    }
}

/// A raw string (`r"..."`, `r#"..."#`, `br"..."`) starting at `i`, and the index after it.
fn raw_string_at(c: &[char], i: usize) -> Option<(String, usize)> {
    let mut j = i;
    if c[j] == 'b' {
        j += 1;
    }
    if c.get(j) != Some(&'r') {
        return None;
    }
    j += 1;
    let mut hashes = 0;
    while c.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    if c.get(j) != Some(&'"') {
        return None;
    }
    j += 1;
    let st = j;
    while j < c.len() {
        if c[j] == '"' && (0..hashes).all(|k| c.get(j + 1 + k) == Some(&'#')) {
            return Some((c[st..j].iter().collect(), j + 1 + hashes));
        }
        j += 1;
    }
    None
}

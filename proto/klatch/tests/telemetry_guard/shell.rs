//! A small reader of one shell command line for the pipe rule (#1899): where its pipelines end, and whether `.` runs as a
//! command. It follows quotes (`'..'`, `".."`, `$'..'`, backslashes), substitutions (`$(..)`, `<(..)`, backquotes) and
//! groups, and it knows the compound commands (`while .. done`, `if .. fi`, `case .. esac`, `{ ..; }`, `( .. )`), so a `;`
//! inside any of them does not end a pipeline. When it is unsure (an unterminated quote or substitution, a group or
//! compound command left open) it does not split at all: the whole line is one pipeline.

/// What the reader found on a line.
pub struct Lexed<'a> {
    /// The pipelines: the line split on each `;`, `&&` and `||` outside quotes, substitutions, groups and compound commands.
    pub pipelines: Vec<&'a str>,
    /// Whether a `.` stands where a command does (after a keyword, a brace, a separator or an assignment).
    pub dot_command: bool,
    /// Whether the line leaves a quote, substitution, group or compound command open (its body is on the next lines).
    pub open: bool,
}

/// After a single-quoted string whose opening quote is before `i`.
fn skip_single(c: &[char], mut i: usize) -> Option<usize> {
    while *c.get(i)? != '\'' {
        i += 1;
    }
    Some(i + 1)
}

/// After a `$'..'` string whose opening quote is before `i` (a backslash escapes the next character).
fn skip_ansi(c: &[char], mut i: usize) -> Option<usize> {
    loop {
        match c.get(i)? {
            '\\' => i += 2,
            '\'' => return Some(i + 1),
            _ => i += 1,
        }
    }
}

/// After a backquoted command whose opening backquote is before `i`.
fn skip_back(c: &[char], mut i: usize) -> Option<usize> {
    loop {
        match c.get(i)? {
            '\\' => i += 2,
            '`' => return Some(i + 1),
            _ => i += 1,
        }
    }
}

/// After a double-quoted string whose opening quote is before `i`; a substitution inside it is skipped whole.
fn skip_double(c: &[char], mut i: usize) -> Option<usize> {
    loop {
        match c.get(i)? {
            '\\' => i += 2,
            '"' => return Some(i + 1),
            '$' if c.get(i + 1) == Some(&'(') => i = skip_paren(c, i + 2)?,
            '`' => i = skip_back(c, i + 1)?,
            _ => i += 1,
        }
    }
}

/// After the `)` that matches a `(` before `i`, quotes and nested parentheses skipped.
fn skip_paren(c: &[char], mut i: usize) -> Option<usize> {
    let mut depth = 1;
    loop {
        match c.get(i)? {
            '\\' => i += 2,
            '\'' => i = skip_single(c, i + 1)?,
            '"' => i = skip_double(c, i + 1)?,
            '`' => i = skip_back(c, i + 1)?,
            '$' if c.get(i + 1) == Some(&'\'') => i = skip_ansi(c, i + 2)?,
            '(' => {
                depth += 1;
                i += 1;
            }
            ')' => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += 1,
        }
    }
}

/// Whether `word` is an assignment (`NAME=value`), after which a command still follows.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Where the reader is in a line: whether the next word is a command, the word being read, and how many compound commands
/// and braces are open.
struct State {
    command_next: bool,
    word: String,
    complex: bool,
    word_is_command: bool,
    compound: i32,
    brace: i32,
    dot: bool,
}

impl State {
    fn add(&mut self, c: char) {
        if self.word.is_empty() && !self.complex {
            self.word_is_command = self.command_next;
        }
        self.word.push(c);
    }

    /// A word the reader does not look inside (quoted, an expansion, a substitution).
    fn add_complex(&mut self) {
        if self.word.is_empty() && !self.complex {
            self.word_is_command = self.command_next;
        }
        self.complex = true;
    }

    /// The word ends: a keyword, brace or assignment at command position changes what comes next.
    fn finish_word(&mut self) {
        let word = std::mem::take(&mut self.word);
        let complex = std::mem::take(&mut self.complex);
        if word.is_empty() && !complex {
            return;
        }
        if complex || !self.word_is_command {
            self.command_next = false;
            return;
        }
        self.command_next = match word.as_str() {
            "if" | "while" | "until" => {
                self.compound += 1;
                true
            }
            "for" | "case" | "select" => {
                self.compound += 1;
                false
            }
            "fi" | "done" | "esac" => {
                self.compound = (self.compound - 1).max(0);
                false
            }
            "{" => {
                self.brace += 1;
                true
            }
            "}" => {
                self.brace = (self.brace - 1).max(0);
                false
            }
            "then" | "do" | "else" | "elif" | "!" | "time" | "coproc" => true,
            "." => {
                self.dot = true;
                false
            }
            w => is_assignment(w),
        };
    }

    fn open(&self, paren: i32) -> bool {
        paren > 0 || self.compound > 0 || self.brace > 0
    }
}

/// Reads `line`; see the module text.
pub fn lex(line: &str) -> Lexed<'_> {
    let chars: Vec<char> = line.chars().collect();
    let mut offsets: Vec<usize> = line.char_indices().map(|(i, _)| i).collect();
    offsets.push(line.len());
    let whole = |dot| Lexed {
        pipelines: vec![line],
        dot_command: dot,
        open: true,
    };
    let mut st = State {
        command_next: true,
        word: String::new(),
        complex: false,
        word_is_command: true,
        compound: 0,
        brace: 0,
        dot: false,
    };
    let mut out = Vec::new();
    let mut start = 0;
    let mut paren = 0_i32;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '\\' => {
                st.add_complex();
                i += 2;
                continue;
            }
            '\'' | '"' | '`' => {
                st.add_complex();
                let after = match c {
                    '\'' => skip_single(&chars, i + 1),
                    '"' => skip_double(&chars, i + 1),
                    _ => skip_back(&chars, i + 1),
                };
                match after {
                    Some(n) => i = n,
                    None => return whole(st.dot),
                }
                continue;
            }
            '$' if matches!(next, Some('(' | '\'')) => {
                st.add_complex();
                let after = if next == Some('(') {
                    skip_paren(&chars, i + 2)
                } else {
                    skip_ansi(&chars, i + 2)
                };
                match after {
                    Some(n) => i = n,
                    None => return whole(st.dot),
                }
                continue;
            }
            '<' | '>' if next == Some('(') => {
                st.add_complex();
                match skip_paren(&chars, i + 2) {
                    Some(n) => i = n,
                    None => return whole(st.dot),
                }
                continue;
            }
            ' ' | '\t' | '\r' | '\n' | '<' | '>' => st.finish_word(),
            '(' => {
                st.finish_word();
                paren += 1;
                st.command_next = true;
            }
            ')' => {
                st.finish_word();
                paren = (paren - 1).max(0);
                st.command_next = true;
            }
            ';' | '&' | '|' => {
                st.finish_word();
                let prev = i.checked_sub(1).map(|p| chars[p]);
                let doubled = next == Some(c) && c != ';' || (c == ';' && next == Some(';'));
                let redirect = c == '&' && (matches!(prev, Some('>' | '<')) || next == Some('>'));
                let ends = (c == ';' && !doubled) || (doubled && c != ';');
                if redirect {
                    // `2>&1`, `&>file`: part of a redirection, not a separator
                } else {
                    st.command_next = true;
                    if ends && !st.open(paren) {
                        out.push(&line[start..offsets[i]]);
                        start = offsets[i + if doubled { 2 } else { 1 }];
                    }
                    if doubled || (c == '|' && next == Some('&')) {
                        i += 1;
                    }
                }
            }
            _ => st.add(c),
        }
        i += 1;
    }
    st.finish_word();
    if st.open(paren) {
        return whole(st.dot);
    }
    out.push(&line[start..]);
    Lexed {
        pipelines: out,
        dot_command: st.dot,
        open: false,
    }
}

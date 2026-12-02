//! A small reader of one shell command line for the pipe rule (#1899): where its pipelines end, and whether `.` runs as a
//! command. It follows quotes (`'..'`, `".."`, `$'..'`, backslashes), substitutions (`$(..)`, `<(..)`, backquotes) and
//! groups, and it knows the compound commands (`while .. done`, `if .. fi`, `case .. esac`, `{ ..; }`, `( .. )`), so a `;`
//! inside any of them does not end a pipeline. It fails closed by principle: when it meets anything it does not model (an
//! unterminated quote, substitution or `${..}`, a group or compound command left open, a function definition, a heredoc,
//! `coproc`, a `case` inside a substitution) it does not split at all, the whole line is one pipeline, so a fetch and
//! the runner that follows it always meet.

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

/// After the `close` character of a span whose opening character is before `i` (a backslash escapes the next character).
fn skip_escaped(c: &[char], mut i: usize, close: char) -> Option<usize> {
    loop {
        match c.get(i)? {
            '\\' => i += 2,
            ch if *ch == close => return Some(i + 1),
            _ => i += 1,
        }
    }
}

/// After a `$'..'` string whose opening quote is before `i`.
fn skip_ansi(c: &[char], i: usize) -> Option<usize> {
    skip_escaped(c, i, '\'')
}

/// After a backquoted command whose opening backquote is before `i`.
fn skip_back(c: &[char], i: usize) -> Option<usize> {
    skip_escaped(c, i, '`')
}

/// After the `}` that closes a `${` whose brace is before `i`: quotes and nested expansions inside it are skipped.
fn skip_brace(c: &[char], mut i: usize) -> Option<usize> {
    loop {
        match c.get(i)? {
            '\\' => i += 2,
            '\'' => i = skip_single(c, i + 1)?,
            '"' => i = skip_double(c, i + 1)?,
            '`' => i = skip_back(c, i + 1)?,
            '$' if c.get(i + 1) == Some(&'(') => i = skip_paren(c, i + 2)?,
            '$' if c.get(i + 1) == Some(&'{') => i = skip_brace(c, i + 2)?,
            '$' if c.get(i + 1) == Some(&'\'') => i = skip_ansi(c, i + 2)?,
            '}' => return Some(i + 1),
            _ => i += 1,
        }
    }
}

/// Whether the word `case` starts at `i` (a `case` inside a substitution has `)` patterns the reader does not follow).
fn case_at(c: &[char], i: usize) -> bool {
    let word = |ch: Option<&char>| ch.is_some_and(|ch| ch.is_ascii_alphanumeric() || *ch == '_');
    let before = i.checked_sub(1).and_then(|p| c.get(p));
    let text: String = c[i..].iter().take(4).collect();
    text == "case" && !word(before) && !word(c.get(i + 4))
}

/// After a double-quoted string whose opening quote is before `i`; a substitution inside it is skipped whole.
fn skip_double(c: &[char], mut i: usize) -> Option<usize> {
    loop {
        match c.get(i)? {
            '\\' => i += 2,
            '"' => return Some(i + 1),
            '$' if c.get(i + 1) == Some(&'(') => i = skip_paren(c, i + 2)?,
            '$' if c.get(i + 1) == Some(&'{') => i = skip_brace(c, i + 2)?,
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
            '$' if c.get(i + 1) == Some(&'{') => i = skip_brace(c, i + 2)?,
            'c' if case_at(c, i) => return None,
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

/// Programs that run the command they are given, so a command word may follow them (`builtin . f`, `command . f`).
const WRAPPERS: &[&str] = &[
    "builtin", "command", "exec", "env", "sudo", "doas", "nohup", "time", "nice", "ionice",
    "stdbuf", "timeout", "setsid",
];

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
    /// A wrapper (`builtin`, `command`, `env`, `sudo`..) started the command: a `.` after it runs as the command.
    in_wrapper: bool,
    /// A construct the reader does not model was met: it must not split.
    unsure: bool,
}

impl State {
    /// A word starts here if none is being read: it is a command when one is next.
    fn begin_word(&mut self) {
        if self.word.is_empty() && !self.complex {
            self.word_is_command = self.command_next;
        }
    }

    fn add(&mut self, c: char) {
        self.begin_word();
        self.word.push(c);
    }

    /// A separator ends the command; the next word is a command.
    fn separator(&mut self) {
        self.command_next = true;
        self.in_wrapper = false;
    }

    /// A word the reader does not look inside (quoted, an expansion, a substitution).
    fn add_complex(&mut self) {
        self.begin_word();
        self.complex = true;
    }

    /// Whether the word being read stands where a command does, or follows a wrapper that runs one.
    fn runs_as_command(&self) -> bool {
        self.word_is_command || self.in_wrapper
    }

    /// The word ends: a keyword, brace or assignment at command position changes what comes next.
    fn finish_word(&mut self) {
        let word = std::mem::take(&mut self.word);
        let complex = std::mem::take(&mut self.complex);
        if word.is_empty() && !complex {
            return;
        }
        let plain_dot = !complex && word == ".";
        if plain_dot && self.runs_as_command() {
            self.dot = true;
        }
        let skipped = complex || !self.word_is_command;
        if skipped {
            self.command_next = false;
            return;
        }
        self.command_next = self.after_command_word(&word);
    }

    /// Whether a command follows the plain word `word` read at command position; keywords and braces count what is open.
    fn after_command_word(&mut self, word: &str) -> bool {
        if let Some(command_next) = self.grouping(word) {
            return command_next;
        }
        let name = word.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        match word {
            "then" | "do" | "else" | "elif" | "!" => true,
            "function" | "coproc" => {
                self.unsure = true;
                true
            }
            _ if WRAPPERS.contains(&name.as_str()) => {
                self.in_wrapper = true;
                true
            }
            w => is_assignment(w),
        }
    }

    /// A word that opens or closes a compound command or a brace group counts it; whether a command follows it, or `None`
    /// when `word` is neither.
    fn grouping(&mut self, word: &str) -> Option<bool> {
        Some(match word {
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
            _ => return None,
        })
    }

    fn open(&self, paren: i32) -> bool {
        paren > 0 || self.compound > 0 || self.brace > 0
    }
}

/// What the reader does with a `$..`, `<(` or `>(` expansion at a position.
enum Expansion {
    /// Not an expansion: the character is read as an ordinary one.
    Absent,
    /// The expansion ends before this index.
    EndsAt(usize),
    /// The expansion is never closed.
    Unterminated,
}

/// Reads the line one character at a time: the state of the words, where the current pipeline started and which
/// pipelines are done.
struct Reader<'a> {
    line: &'a str,
    chars: Vec<char>,
    /// The byte offset of each character, and of the end of the line.
    offsets: Vec<usize>,
    st: State,
    pipelines: Vec<&'a str>,
    start: usize,
    paren: i32,
}

impl<'a> Reader<'a> {
    fn new(line: &'a str) -> Self {
        let mut offsets: Vec<usize> = line.char_indices().map(|(i, _)| i).collect();
        offsets.push(line.len());
        Reader {
            line,
            chars: line.chars().collect(),
            offsets,
            st: State {
                command_next: true,
                word: String::new(),
                complex: false,
                word_is_command: true,
                compound: 0,
                brace: 0,
                dot: false,
                in_wrapper: false,
                unsure: false,
            },
            pipelines: Vec::new(),
            start: 0,
            paren: 0,
        }
    }

    /// The reader gives up: the line is one pipeline, and a `.` word anywhere may run as a command.
    fn whole(&self, open: bool) -> Lexed<'a> {
        Lexed {
            pipelines: vec![self.line],
            dot_command: self.st.dot || self.line.split_ascii_whitespace().any(|w| w == "."),
            open,
        }
    }

    fn read(mut self) -> Lexed<'a> {
        let mut i = 0;
        while i < self.chars.len() {
            match self.step(i) {
                Some(next) => i = next,
                None => return self.whole(true),
            }
        }
        self.st.finish_word();
        let open = self.st.open(self.paren);
        if open || self.st.unsure {
            return self.whole(open);
        }
        self.pipelines.push(&self.line[self.start..]);
        Lexed {
            pipelines: self.pipelines,
            dot_command: self.st.dot,
            open: false,
        }
    }

    /// Reads the character at `i`; the index of the next one to read, or `None` when the reader gives up.
    fn step(&mut self, i: usize) -> Option<usize> {
        let c = self.chars[i];
        let next = self.chars.get(i + 1).copied();
        match c {
            '\\' => {
                match next {
                    Some(n) => self.st.add(n),
                    None => self.st.add_complex(),
                }
                return Some(i + 2);
            }
            '\'' | '"' | '`' => return self.quoted(c, i),
            _ => {}
        }
        match self.expansion(c, next, i) {
            Expansion::EndsAt(end) => {
                self.st.add_complex();
                return Some(end);
            }
            Expansion::Unterminated => return None,
            Expansion::Absent => {}
        }
        match c {
            '<' if is_heredoc(&self.chars, i) => {
                // a heredoc: its body is on the next lines. Giving up here changes no verdict today (a `;` after the
                // marker never separates a fetch from its runner), it keeps the reader closed if a body is ever joined in.
                self.st.unsure = true;
                self.st.finish_word();
            }
            ' ' | '\t' | '\r' | '\n' | '<' | '>' => self.st.finish_word(),
            '(' => self.open_paren(i),
            ')' => {
                self.st.finish_word();
                self.paren = (self.paren - 1).max(0);
                self.st.separator();
            }
            ';' | '&' | '|' => return Some(self.separator(i, c, next)),
            _ => self.st.add(c),
        }
        Some(i + 1)
    }

    /// A quoted span opening at `i`: the index after it, or `None` when it is never closed.
    fn quoted(&mut self, quote: char, i: usize) -> Option<usize> {
        let end = match quote {
            '\'' => skip_single(&self.chars, i + 1),
            '"' => skip_double(&self.chars, i + 1),
            _ => skip_back(&self.chars, i + 1),
        }?;
        // what is inside plain quotes is part of the word; an expansion makes the word one the reader skips
        let inside = &self.chars[i + 1..end - 1];
        let expands = inside.iter().any(|ch| *ch == '$' || *ch == '`');
        let skipped_word = quote == '`' || (quote == '"' && expands);
        if skipped_word {
            self.st.add_complex();
        } else {
            // a backslash is kept only inside single quotes
            let keeps = |ch: &&char| **ch != '\\' || quote == '\'';
            for ch in inside.iter().filter(keeps) {
                self.st.add(*ch);
            }
        }
        Some(end)
    }

    /// The `${..}`, `$(..)`, `$'..'`, `<(..)` or `>(..)` that starts at `i`, if one does.
    fn expansion(&self, c: char, next: Option<char>, i: usize) -> Expansion {
        let end = match (c, next) {
            ('$', Some('{')) => skip_brace(&self.chars, i + 2),
            ('$' | '<' | '>', Some('(')) => skip_paren(&self.chars, i + 2),
            ('$', Some('\'')) => skip_ansi(&self.chars, i + 2),
            _ => return Expansion::Absent,
        };
        end.map_or(Expansion::Unterminated, Expansion::EndsAt)
    }

    /// A `(` at `i` opens a group, which ends the command before it and starts one.
    fn open_paren(&mut self, i: usize) {
        self.st.finish_word();
        let mut j = i + 1;
        while self.chars.get(j).is_some_and(|ch| ch.is_ascii_whitespace()) {
            j += 1;
        }
        // `name() { .. }`: a function definition is one unit
        self.st.unsure |= self.chars.get(j) == Some(&')');
        self.paren += 1;
        self.st.separator();
    }

    /// A `;`, `&` or `|` at `i`; the index of the next character to read.
    fn separator(&mut self, i: usize, c: char, next: Option<char>) -> usize {
        self.st.finish_word();
        let prev = i.checked_sub(1).map(|p| self.chars[p]);
        let doubled = next == Some(c);
        if is_redirect_ampersand(c, prev, next) {
            // `2>&1`, `&>file`: part of a redirection, not a separator
            return i + 1;
        }
        // `;`, `&&` and `||` end a pipeline; `;;`, `&` and `|` do not
        let ends_pipeline = if c == ';' { !doubled } else { doubled };
        self.st.separator();
        if ends_pipeline && !self.st.open(self.paren) {
            self.pipelines.push(&self.line[self.start..self.offsets[i]]);
            // Starting one character early (`i + 1` for `&&`/`||`) is not observable: the next pipeline
            // would begin with the second `&` or `|`, which the stage split and the reader both read as a
            // separator with nothing before it, so the same stages and the same command words result.
            self.start = self.offsets[i + if doubled { 2 } else { 1 }];
        }
        let two_characters = doubled || (c == '|' && next == Some('&'));
        i + 1 + usize::from(two_characters)
    }
}

/// Whether the character `c` between `prev` and `next` is the `&` of a redirection (`2>&1`, `<&3`, `&>file`).
fn is_redirect_ampersand(c: char, prev: Option<char>, next: Option<char>) -> bool {
    let after_redirect = matches!(prev, Some('>' | '<'));
    c == '&' && (after_redirect || next == Some('>'))
}

/// Whether the `<` at `i` starts a heredoc (`<<`, but not the here-string `<<<`).
fn is_heredoc(c: &[char], i: usize) -> bool {
    c.get(i + 1) == Some(&'<') && c.get(i + 2) != Some(&'<')
}

/// Reads `line`; see the module text.
pub fn lex(line: &str) -> Lexed<'_> {
    Reader::new(line).read()
}

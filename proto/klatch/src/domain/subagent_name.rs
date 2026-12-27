//! Does a shell command run klatch without naming itself (#1152)? A subagent the harness runs inside the session's own
//! process has no process of its own and no agent id in its environment, so a klatch command it runs would resolve to
//! the parent's member. The PreToolUse hook does see `agent_id`, so it refuses such a command from a subagent unless
//! the command names the subagent itself. The command text is data: it is tokenized, never run.

/// True when `command` invokes klatch and sets no name for itself: no `KLATCH_NAME=<name>` and no `--as-member`.
pub fn invokes_klatch_unnamed(command: &str) -> bool {
    let (klatch, named) = scan(command, 0);
    klatch && !named
}

/// How deep `sh -c '...'` and `eval` strings are looked into.
const MAX_DEPTH: usize = 4;

/// Shell words that may stand before a command word. Only exact words, and only before the command word.
const KEYWORDS: [&str; 10] = [
    "!", "{", "if", "elif", "then", "else", "do", "while", "until", "coproc",
];

/// A program that runs the command given after its own arguments.
struct Wrapper {
    name: &'static str,
    /// Short options that take a value, attached (`-ubob`) or as the next word.
    short: &'static str,
    /// Long options that take the next word as their value when written without `=`.
    long: &'static [&'static str],
    /// Words of its own before the command, after the options (the duration of `timeout`).
    operands: usize,
    /// Short options that only look the command up, so nothing runs.
    lookup: &'static str,
}

const fn wrapper(name: &'static str, short: &'static str) -> Wrapper {
    Wrapper {
        name,
        short,
        long: &[],
        operands: 0,
        lookup: "",
    }
}

const TIMEOUT_LONG: &[&str] = &["--signal", "--kill-after"];

const WRAPPERS: [Wrapper; 15] = [
    Wrapper {
        long: &["--unset", "--chdir", "--split-string"],
        ..wrapper("env", "uCPS")
    },
    Wrapper {
        lookup: "vV",
        ..wrapper("command", "")
    },
    wrapper("exec", "a"),
    Wrapper {
        long: &["--output", "--format"],
        ..wrapper("time", "of")
    },
    wrapper("nohup", ""),
    Wrapper {
        long: &["--adjustment"],
        ..wrapper("nice", "n")
    },
    Wrapper {
        long: &["--user", "--group", "--chdir", "--host", "--prompt"],
        ..wrapper("sudo", "ugCDhprtURT")
    },
    wrapper("builtin", ""),
    Wrapper {
        long: &[
            "--max-args",
            "--max-procs",
            "--max-chars",
            "--arg-file",
            "--delimiter",
        ],
        ..wrapper("xargs", "nILPsadEJR")
    },
    Wrapper {
        long: TIMEOUT_LONG,
        operands: 1,
        ..wrapper("timeout", "sk")
    },
    Wrapper {
        long: TIMEOUT_LONG,
        operands: 1,
        ..wrapper("gtimeout", "sk")
    },
    Wrapper {
        long: &["--input", "--output", "--error"],
        ..wrapper("stdbuf", "ioe")
    },
    wrapper("gstdbuf", "ioe"),
    wrapper("setsid", ""),
    wrapper("caffeinate", "tw"),
];

impl Wrapper {
    /// What the option word `flag` of this wrapper means for the words after it.
    fn option(&self, flag: &str) -> Flag {
        if flag.starts_with("--") {
            return Flag::value_if(self.long.contains(&flag));
        }
        let letters = &flag[1..];
        for (at, c) in letters.char_indices() {
            if self.lookup.contains(c) {
                return Flag::Lookup;
            }
            if self.short.contains(c) {
                return Flag::value_if(at + c.len_utf8() == letters.len());
            }
        }
        Flag::Alone
    }
}

enum Flag {
    Alone,
    /// The next word is the value of this option.
    TakesNext,
    /// The wrapper only reports on the command.
    Lookup,
}

impl Flag {
    fn value_if(takes_next: bool) -> Self {
        if takes_next {
            Self::TakesNext
        } else {
            Self::Alone
        }
    }
}

/// Shells whose `-c` string is looked into.
const SHELLS: [&str; 5] = ["sh", "bash", "zsh", "dash", "ksh"];

/// (a command word is klatch, a word names the member) over the whole text.
fn scan(command: &str, depth: usize) -> (bool, bool) {
    let (mut klatch, mut named) = (false, false);
    let (commands, bodies) = segments(command);
    for words in &commands {
        named |= words.iter().any(|w| names_member(w));
        let (k, n) = scan_simple(words, depth);
        klatch |= k;
        named |= n;
    }
    // a heredoc body or a here-string is text, unless the command it feeds is a shell
    let strings = commands.iter().enumerate().flat_map(|(at, words)| {
        let strings = here_strings(words).into_iter();
        strings.map(move |text| (at, text))
    });
    for (at, script) in bodies
        .iter()
        .map(|(at, body)| (*at, body.as_str()))
        .chain(strings)
    {
        if depth < MAX_DEPTH && runs_a_shell(&commands[at]) {
            let (k, n) = scan(script, depth + 1);
            klatch |= k;
            named |= n;
        }
    }
    (klatch, named)
}

/// The texts of the here-strings of one simple command: the rest of a `<<<word`, or the word after a bare `<<<`.
fn here_strings(words: &[String]) -> Vec<&str> {
    let mut words = words.iter().map(String::as_str);
    let mut texts = Vec::new();
    while let Some(word) = words.next() {
        let op = word.trim_start_matches(|c: char| c.is_ascii_digit());
        match op.strip_prefix("<<<") {
            Some("") => texts.extend(words.next()),
            Some(text) => texts.push(text),
            None => {}
        }
    }
    texts
}

/// A word that stands before a command word without being a program: an assignment or a shell keyword.
fn is_leading_word(word: &str) -> bool {
    is_assignment(word) || KEYWORDS.contains(&word)
}

fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// What `command_word` found.
enum Found<'a> {
    /// The basename of the command word.
    Word(&'a str),
    /// `env -S 'text'`: env splits the text into words and runs them.
    EnvSplit(String),
}

/// A redirection word that stands before a command word: `>out`, `2>err`, `<in`, `>>log`, `<<<word`, or the bare operator whose
/// target is the next word. Returns how many more words it takes (0 or 1).
fn redirection(word: &str) -> Option<usize> {
    let op = word.trim_start_matches(|c: char| c.is_ascii_digit());
    let target = op
        .strip_prefix(">>")
        .or_else(|| op.strip_prefix("<<<"))
        .or_else(|| op.strip_prefix(['>', '<']))?;
    Some(usize::from(target.is_empty()))
}

/// The value of `env -S` in `flag` (a short cluster such as `-S` or `-Sx`, or `--split-string[=x]`); None when the
/// flag is not a split-string option. Some(None) when the value is the next word.
fn split_string_value(flag: &str) -> Option<Option<&str>> {
    if let Some(long) = flag.strip_prefix("--") {
        return match long.strip_prefix("split-string") {
            Some("") => Some(None),
            Some(v) => v.strip_prefix('=').map(Some),
            None => None,
        };
    }
    let letters = flag.strip_prefix('-')?;
    let (at, _) = letters.char_indices().find(|&(_, c)| c == 'S')?;
    let value = &letters[at + 1..];
    Some((!value.is_empty()).then_some(value))
}

/// The command word of one simple command, with `rest` left at its arguments. Assignments, keywords, leading
/// redirections and wrappers with their options, option values and operands are passed over. None when no command
/// runs.
fn command_word<'a>(rest: &mut impl Iterator<Item = &'a str>) -> Option<Found<'a>> {
    let mut current: Option<&Wrapper> = None;
    let mut operands = 0;
    while let Some(word) = rest.next() {
        if passed_over(word, rest) {
            continue;
        }
        if word.starts_with('-') && word.len() > 1 {
            match wrapper_option(current, word, rest) {
                Step::On => {}
                Step::Done(found) => return found,
            }
        } else if operands > 0 {
            operands -= 1;
        } else {
            let base = basename(word);
            let Some(found) = WRAPPERS.iter().find(|w| w.name == base) else {
                return Some(Found::Word(base));
            };
            current = Some(found);
            operands = found.operands;
        }
    }
    None
}

/// An assignment, keyword or redirection; a redirection whose target is the next word takes that word too.
fn passed_over<'a>(word: &str, rest: &mut impl Iterator<Item = &'a str>) -> bool {
    if is_leading_word(word) {
        return true;
    }
    let Some(extra) = redirection(word) else {
        return false;
    };
    if extra > 0 {
        rest.next();
    }
    true
}

/// What an option of the current wrapper does to the search for the command word.
enum Step<'a> {
    On,
    Done(Option<Found<'a>>),
}

/// One option word, taking its value from `rest` when it has one there.
fn wrapper_option<'a>(
    current: Option<&Wrapper>,
    word: &'a str,
    rest: &mut impl Iterator<Item = &'a str>,
) -> Step<'a> {
    if current.is_some_and(|w| w.name == "env")
        && let Some(value) = split_string_value(word)
    {
        let text = value.or_else(|| rest.next());
        return Step::Done(text.map(|t| Found::EnvSplit(t.to_string())));
    }
    match current.map_or(Flag::Alone, |w| w.option(word)) {
        Flag::Alone => {}
        Flag::TakesNext => {
            rest.next();
        }
        Flag::Lookup => return Step::Done(None),
    }
    Step::On
}

/// (the command word is klatch, a shell string it runs names the member) for one simple command.
fn scan_simple(words: &[String], depth: usize) -> (bool, bool) {
    let mut rest = words.iter().map(String::as_str);
    match command_word(&mut rest) {
        Some(Found::Word("klatch")) => (true, false),
        Some(Found::Word(shell)) if depth < MAX_DEPTH && SHELLS.contains(&shell) => {
            scan_dash_c(rest, depth)
        }
        // `eval` joins its arguments and runs the result as shell text
        Some(Found::Word("eval")) if depth < MAX_DEPTH => {
            scan(&rest.collect::<Vec<_>>().join(" "), depth + 1)
        }
        // `env -S 'text' args`: the words of the text, then the rest, are the command
        Some(Found::EnvSplit(text)) if depth < MAX_DEPTH => {
            let mut inner: Vec<String> = segments(&text).0.into_iter().flatten().collect();
            inner.extend(rest.map(str::to_string));
            let named = inner.iter().any(|w| names_member(w));
            let (k, n) = scan_simple(&inner, depth + 1);
            (k, n || named)
        }
        _ => (false, false),
    }
}

/// True when the command word of `words` is a shell: a heredoc given to it is a script it runs.
fn runs_a_shell(words: &[String]) -> bool {
    matches!(command_word(&mut words.iter().map(String::as_str)),
        Some(Found::Word(w)) if SHELLS.contains(&w))
}

/// `bash -c 'klatch ...'`: the command is the word after the flags that include c.
fn scan_dash_c<'a>(args: impl Iterator<Item = &'a str>, depth: usize) -> (bool, bool) {
    let mut flags_have_c = false;
    for w in args {
        if !w.starts_with('-') {
            return if flags_have_c {
                scan(w, depth + 1)
            } else {
                (false, false)
            };
        }
        flags_have_c |= w.len() > 1 && !w.starts_with("--") && w.contains('c');
    }
    (false, false)
}

/// `KLATCH_NAME=<name>` (a non-empty name) or `--as-member <name>` / `--as-member=<name>`; the word after a bare
/// `--as-member` is not checked, a typed flag with no name fails in klatch itself.
fn names_member(word: &str) -> bool {
    word.strip_prefix("KLATCH_NAME=")
        .is_some_and(|n| !n.is_empty())
        || word == "--as-member"
        || word
            .strip_prefix("--as-member=")
            .is_some_and(|n| !n.is_empty())
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The simple commands of a shell text as lists of words with quotes removed. Quoted text is one word and its
/// separators do not split; an unquoted `;`, `&`, `|`, newline, parenthesis or backtick ends a command. Not a shell:
/// it never expands anything and reads only enough to find the command word of each part. Also the heredoc bodies, each
/// with the index of the command it feeds. A backslash before a newline is removed, as a shell does.
fn segments(command: &str) -> (Vec<Vec<String>>, Vec<(usize, String)>) {
    let mut split = Splitter::default();
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        split.feed(c, &mut chars);
    }
    split.finish()
}

/// The state of `segments`: finished commands, the words of the open one, the open word and the open quote.
#[derive(Default)]
struct Splitter {
    out: Vec<Vec<String>>,
    words: Vec<String>,
    word: String,
    in_word: bool,
    quote: Option<char>,
    /// Heredocs opened on the current line: (delimiter, tabs are stripped from the lines, the command that owns it).
    pending: Vec<(String, bool, Option<usize>)>,
    bodies: Vec<(usize, String)>,
}

impl Splitter {
    fn end_word(&mut self) {
        if self.in_word {
            self.words.push(std::mem::take(&mut self.word));
            self.in_word = false;
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if !self.words.is_empty() {
            self.out.push(std::mem::take(&mut self.words));
            for p in &mut self.pending {
                p.2.get_or_insert(self.out.len() - 1);
            }
        }
    }

    /// The character after a backslash, taken literally; a backslash and a newline vanish.
    fn escaped(&mut self, chars: &mut std::str::Chars) {
        if let Some(n) = chars.next()
            && n != '\n'
        {
            self.word.push(n);
        }
    }

    /// After a `<`: `<[-]WORD` makes `<<[-]WORD` a heredoc; remember its delimiter and read it. False (nothing read)
    /// when it is not a heredoc: a `<<` that no delimiter word follows (`$((1<<2))`).
    fn open_heredoc(&mut self, chars: &mut std::str::Chars) -> bool {
        let mut look = chars.clone();
        let Some(tabs) = heredoc_operator(&mut look) else {
            return false;
        };
        let delim = heredoc_delimiter(&mut look);
        *chars = look;
        self.pending.push((delim, tabs, None));
        true
    }

    /// After the newline that ends a line with heredocs: read their bodies up to each delimiter line.
    fn read_bodies(&mut self, chars: &mut std::str::Chars) {
        for (delim, tabs, owner) in std::mem::take(&mut self.pending) {
            let body = read_body(chars, &delim, tabs);
            if let Some(at) = owner {
                self.bodies.push((at, body));
            }
        }
    }

    fn feed(&mut self, c: char, chars: &mut std::str::Chars) {
        match self.quote {
            Some(q) if c == q => self.quote = None,
            Some('"') if c == '\\' => self.escaped(chars),
            Some(_) => self.word.push(c),
            None => self.feed_unquoted(c, chars),
        }
    }

    fn feed_unquoted(&mut self, c: char, chars: &mut std::str::Chars) {
        match c {
            '\'' | '"' => {
                self.quote = Some(c);
                self.in_word = true;
            }
            '\\' if chars.clone().next() == Some('\n') => {
                chars.next();
            }
            '\\' => {
                self.in_word = true;
                self.escaped(chars);
            }
            // a here-string: consume all three, or the last two read as `<<`
            '<' if chars.as_str().starts_with("<<") => {
                chars.nth(1);
                // it ends the word before it, unless that is its file descriptor (`0<<<x`)
                if !self.word.chars().all(|c| c.is_ascii_digit()) {
                    self.end_word();
                }
                self.in_word = true;
                self.word.push_str("<<<");
            }
            '<' if self.open_heredoc(chars) => {}
            c if c.is_whitespace() && c != '\n' => self.end_word(),
            '\n' => {
                self.end_command();
                self.read_bodies(chars);
            }
            ';' | '&' | '|' | '(' | ')' | '`' => self.end_command(),
            c => {
                self.in_word = true;
                self.word.push(c);
            }
        }
    }

    fn finish(mut self) -> (Vec<Vec<String>>, Vec<(usize, String)>) {
        self.end_command();
        (self.out, self.bodies)
    }
}

/// The rest of `<<[-]` and the blanks after it, when a delimiter word follows: whether tabs are stripped. `look` is
/// left at the delimiter; on None it is to be thrown away.
fn heredoc_operator(look: &mut std::str::Chars) -> Option<bool> {
    if look.next() != Some('<') {
        return None;
    }
    let tabs = look.clone().next() == Some('-');
    if tabs {
        look.next();
    }
    while matches!(look.clone().next(), Some(' ' | '\t')) {
        look.next();
    }
    let starts_a_word = |c: char| c.is_alphabetic() || matches!(c, '_' | '\'' | '"' | '\\');
    look.clone()
        .next()
        .is_some_and(starts_a_word)
        .then_some(tabs)
}

/// The delimiter word with its quotes and backslashes removed, up to the first unquoted blank or operator.
fn heredoc_delimiter(look: &mut std::str::Chars) -> String {
    let (mut delim, mut quote) = (String::new(), None);
    while let Some(c) = look.clone().next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => delim.push(c),
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '\\' => {}
            None if c.is_whitespace() || ";|&<>()".contains(c) => break,
            None => delim.push(c),
        }
        look.next();
    }
    delim
}

/// The lines up to the delimiter line (or the end), each with its newline; the delimiter line is read and left out.
fn read_body(chars: &mut std::str::Chars, delim: &str, tabs: bool) -> String {
    let mut body = String::new();
    while !chars.as_str().is_empty() {
        let rest = chars.as_str();
        let end = rest.find('\n').unwrap_or(rest.len());
        let line = rest[..end].to_string();
        chars.by_ref().take(line.chars().count() + 1).for_each(drop);
        let text = if tabs {
            line.trim_start_matches('\t')
        } else {
            &line
        };
        if text == delim {
            break;
        }
        body.push_str(&line);
        body.push('\n');
    }
    body
}

#[cfg(test)]
mod tests;

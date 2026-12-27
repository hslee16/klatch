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
    // a heredoc body is text, unless the command it feeds is a shell
    for (at, body) in bodies {
        if depth < MAX_DEPTH && runs_a_shell(&commands[at]) {
            let (k, n) = scan(&body, depth + 1);
            klatch |= k;
            named |= n;
        }
    }
    (klatch, named)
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
        if is_leading_word(word) {
            continue;
        }
        if let Some(extra) = redirection(word) {
            if extra > 0 {
                rest.next();
            }
            continue;
        }
        if word.starts_with('-') && word.len() > 1 {
            if current.is_some_and(|w| w.name == "env")
                && let Some(value) = split_string_value(word)
            {
                let text = value.or_else(|| rest.next())?;
                return Some(Found::EnvSplit(text.to_string()));
            }
            match current.map_or(Flag::Alone, |w| w.option(word)) {
                Flag::Alone => {}
                Flag::TakesNext => {
                    rest.next();
                }
                Flag::Lookup => return None,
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
        if look.next() != Some('<') {
            return false;
        }
        let tabs = look.clone().next() == Some('-');
        if tabs {
            look.next();
        }
        while matches!(look.clone().next(), Some(' ' | '\t')) {
            look.next();
        }
        if !look
            .clone()
            .next()
            .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '\'' | '"' | '\\'))
        {
            return false;
        }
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
        *chars = look;
        self.pending.push((delim, tabs, None));
        true
    }

    /// After the newline that ends a line with heredocs: read their bodies up to each delimiter line.
    fn read_bodies(&mut self, chars: &mut std::str::Chars) {
        for (delim, tabs, owner) in std::mem::take(&mut self.pending) {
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

#[cfg(test)]
mod tests {
    use super::invokes_klatch_unnamed as unnamed;

    /// Every command in `commands` is (or is not, per `want`) an unnamed klatch command.
    fn check(commands: &[&str], want: bool) {
        for c in commands {
            assert_eq!(unnamed(c), want, "{c}");
        }
    }

    #[test]
    fn a_bare_klatch_command_is_unnamed() {
        check(
            &[
                "klatch post lobby hi",
                "./proto/target/debug/klatch --discover join lobby",
                "/usr/local/bin/klatch who lobby",
            ],
            true,
        );
    }

    #[test]
    fn a_command_that_sets_its_name_is_named() {
        check(
            &[
                "KLATCH_NAME=t1-1 klatch post lobby hi",
                "env KLATCH_NAME=t1-1 klatch post lobby hi",
                "export KLATCH_NAME=t1-1 && klatch post lobby hi",
                "klatch --as-member t1-1 post lobby hi",
                "klatch --as-member=t1-1 post lobby hi",
            ],
            false,
        );
    }

    #[test]
    fn an_empty_name_does_not_count() {
        check(
            &[
                "KLATCH_NAME= klatch post lobby hi",
                "KLATCH_NAME=\"\" klatch post lobby hi",
            ],
            true,
        );
    }

    #[test]
    fn a_command_that_is_not_klatch_is_never_flagged() {
        check(
            &[
                "cargo test",
                "git commit -m 'fix klatch post'",
                "grep klatch README.md",
                "echo \"run klatch post; later\"",
                "ls proto/klatch",
                "cat klatch.toml",
                "",
            ],
            false,
        );
    }

    #[test]
    fn klatch_anywhere_in_a_pipeline_or_list_is_found() {
        check(
            &[
                "cd proto && klatch who lobby",
                "echo hi | klatch post lobby -",
                "true; klatch who lobby",
                "cd x\nklatch who lobby",
                "x=$(klatch who lobby)",
                "echo `klatch who lobby`",
                "(klatch who lobby)",
            ],
            true,
        );
    }

    #[test]
    fn a_name_anywhere_in_the_text_counts_as_the_subagent_naming_itself() {
        // conservative toward allowing a command that names itself somewhere: a subagent that wrote KLATCH_NAME=<name>
        // in its command has understood the rule
        check(&["KLATCH_NAME=a klatch who lobby; klatch who lobby"], false);
    }

    #[test]
    fn wrappers_and_shell_dash_c_are_looked_through() {
        check(
            &[
                "env FOO=1 klatch who lobby",
                "FOO=1 klatch who lobby",
                "time klatch who lobby",
                "command klatch who lobby",
                "bash -c 'klatch who lobby'",
                "sh -c \"cd x && klatch who lobby\"",
            ],
            true,
        );
        check(
            &[
                "bash -c 'KLATCH_NAME=a klatch who lobby'",
                "bash -c 'cargo test'",
            ],
            false,
        );
    }

    #[test]
    fn a_wrapper_that_takes_a_value_does_not_hide_klatch() {
        check(
            &[
                "timeout 60 klatch wait lobby",
                "timeout -s KILL -k 5 60s klatch wait lobby",
                "timeout --signal KILL --kill-after=5 60 klatch wait lobby",
                "timeout --preserve-status -- 60 klatch wait lobby",
                "gtimeout 60 klatch wait lobby",
                "/usr/bin/timeout 60 klatch wait lobby",
                "/usr/bin/env klatch read lobby",
                "nice -n 5 klatch read lobby",
                "nice --adjustment 5 klatch read lobby",
                "nice -5 klatch read lobby",
                "stdbuf -o L klatch read lobby",
                "stdbuf -oL -e 0 klatch read lobby",
                "sudo -u bob klatch read lobby",
                "sudo -nu bob klatch read lobby",
                "sudo -ubob klatch read lobby",
                "sudo --user bob klatch read lobby",
                "echo a | xargs --max-args 1 klatch post lobby",
                "env -u FOO klatch read lobby",
                "env -C /w FOO=1 klatch read lobby",
                "exec -a other klatch read lobby",
                "echo a | xargs -n 1 klatch post lobby",
                "echo a | xargs -I {} klatch post lobby {}",
                "time -o out.txt klatch who lobby",
                "nohup timeout 60 nice -n 5 klatch wait lobby",
                "timeout 60 bash -c 'klatch who lobby'",
            ],
            true,
        );
    }

    #[test]
    fn a_shell_keyword_does_not_hide_klatch() {
        check(
            &[
                "for r in a b; do klatch read $r; done",
                "if klatch who lobby; then echo ok; fi",
                "if true; then klatch post lobby hi; fi",
                "if false; then :; elif klatch who lobby; then :; fi",
                "if false; then :; else klatch post lobby hi; fi",
                "while klatch wait lobby; do :; done",
                "until klatch wait lobby; do :; done",
                "{ klatch who lobby; }",
                "f() { klatch who lobby; }",
                "if ! klatch who lobby; then :; fi",
                "do timeout 5 klatch wait lobby",
            ],
            true,
        );
    }

    #[test]
    fn eval_text_is_looked_into() {
        check(
            &[
                "eval \"klatch post lobby hi\"",
                "eval klatch post lobby hi",
                "eval -- 'cd x && klatch who lobby'",
                "timeout 5 sh -c 'eval \"klatch who lobby\"'",
            ],
            true,
        );
        check(
            &[
                "eval \"KLATCH_NAME=a klatch who lobby\"",
                "eval 'cargo test -p klatch'",
                "eval \"$(ssh-agent -s)\"",
                "eval \"echo 'klatch post'\"",
            ],
            false,
        );
    }

    #[test]
    fn a_name_still_counts_behind_a_wrapper_or_a_keyword() {
        check(
            &[
                "KLATCH_NAME=a timeout 60 klatch wait lobby",
                "timeout 60 env KLATCH_NAME=a klatch wait lobby",
                "for r in a b; do KLATCH_NAME=a klatch read $r; done",
                "if klatch --as-member a who lobby; then :; fi",
            ],
            false,
        );
    }

    #[test]
    fn a_wrapped_or_keyworded_command_that_only_mentions_klatch_is_allowed() {
        check(
            &[
                "timeout 600 cargo test -p klatch",
                "timeout -k klatch 60 cargo test",
                "nice -n 5 cargo build -p klatch",
                "sudo -u klatch ls",
                "env -u klatch cargo test",
                "stdbuf -oL grep klatch README.md",
                "echo a | xargs -n 1 grep klatch",
                "echo a | xargs -I klatch echo klatch",
                "time grep klatch README.md",
                "if grep -q klatch README.md; then echo klatch; fi",
                "for f in klatch other; do cat $f; done",
                "while read -r klatch; do echo $klatch; done",
                "{ ls proto/klatch; }",
                "echo if klatch",
                "git log --grep 'do klatch'",
                "case $x in a) echo klatch;; esac",
                "command -v klatch",
                "command -V klatch",
                "if command -v klatch >/dev/null; then echo found; fi",
                "timeout 60",
            ],
            false,
        );
    }

    #[test]
    fn a_quoted_separator_does_not_start_a_command() {
        check(
            &["echo 'a; klatch post'", "echo \"a | klatch post\""],
            false,
        );
    }

    #[test]
    fn a_backslash_line_continuation_is_joined_as_a_shell_does() {
        check(
            &[
                "cd x && \\\nklatch who",
                "timeout 5 \\\n klatch who",
                "kla\\\ntch who lobby",
                "echo hi && \\\n\\\nklatch who",
                "bash -c \"cd x && \\\nklatch who\"",
            ],
            true,
        );
        check(
            &[
                "cd x && \\\nKLATCH_NAME=a klatch who",
                "cd x && \\\ngrep klatch README.md",
                "echo a \\\n klatch",
            ],
            false,
        );
    }

    #[test]
    fn a_leading_redirection_does_not_hide_klatch() {
        check(
            &[
                ">out.txt klatch who",
                "> out.txt klatch who",
                "2>err.txt klatch who lobby",
                "<in.txt klatch post lobby -",
                ">>log klatch who",
                ">out.txt timeout 5 klatch who",
                "FOO=1 >out klatch who",
            ],
            true,
        );
        check(
            &[
                ">out.txt KLATCH_NAME=a klatch who",
                ">out.txt grep klatch README.md",
                "> out.txt echo klatch",
                ">out.txt",
            ],
            false,
        );
    }

    #[test]
    fn env_split_string_is_looked_into() {
        check(
            &[
                "env -S 'klatch who'",
                "env -S 'klatch who' lobby",
                "env -Sklatch who",
                "env --split-string 'klatch who lobby'",
                "env --split-string='klatch who lobby'",
                "env -i -S 'FOO=1 klatch who'",
                "timeout 5 env -S 'klatch wait lobby'",
            ],
            true,
        );
        check(
            &[
                "env -S 'KLATCH_NAME=a klatch who'",
                "env -S 'cargo test -p klatch'",
                "env -S 'grep klatch README.md'",
                "echo env -S klatch",
            ],
            false,
        );
    }

    #[test]
    fn more_wrappers_are_looked_through() {
        check(
            &[
                "setsid klatch wait lobby",
                "setsid -f klatch wait lobby",
                "setsid --fork --wait klatch wait lobby",
                "caffeinate klatch wait lobby",
                "caffeinate -i klatch wait lobby",
                "caffeinate -t 60 klatch wait lobby",
                "caffeinate -dimsu -w 123 klatch wait lobby",
                "coproc klatch wait lobby",
                "nohup setsid caffeinate -i klatch wait lobby",
            ],
            true,
        );
        check(
            &[
                "setsid grep klatch README.md",
                "caffeinate -t 60 cargo test -p klatch",
                "KLATCH_NAME=a setsid klatch wait lobby",
                "echo setsid klatch",
                "echo coproc klatch",
                "caffeinate -t 60",
            ],
            false,
        );
    }

    #[test]
    fn a_heredoc_body_is_text_not_commands() {
        check(
            &[
                "cat <<'EOF'\nklatch post lobby hi\nEOF",
                "cat <<EOF\nklatch post lobby hi\nEOF",
                "cat <<-EOF\n\tklatch post lobby hi\n\tEOF",
                "cat > notes.txt <<\"END\"\nwhile klatch wait lobby; do :; done\nEND",
                "cat <<EOF\nklatch who\nEOF\ncargo test",
                "git commit -F - <<'EOF'\nklatch: fix the guard\nEOF",
            ],
            false,
        );
        check(
            &[
                "cat <<'EOF'\nhi\nEOF\nklatch who lobby",
                "cat <<EOF && klatch who lobby\nhi\nEOF",
                "bash <<'EOF'\nklatch who lobby\nEOF",
                "sh <<EOF\ncd x\nklatch who lobby\nEOF",
                "echo $((1<<2)); klatch who lobby",
                "cat <<<klatch; klatch who lobby",
            ],
            true,
        );
        check(&["bash <<'EOF'\nKLATCH_NAME=a klatch who\nEOF"], false);
    }

    #[test]
    fn a_here_string_is_not_a_heredoc() {
        check(
            &[
                "cat <<<x\nklatch post lobby hi",
                "cat <<< x\nklatch post lobby hi",
                "grep a <<<'x'\ncargo test\nklatch who",
                "<<<x klatch who",
                "<<< x klatch who",
            ],
            true,
        );
        check(&["cat <<<klatch\ncargo test"], false);
    }
}

//! `klatch admin shell` (#1233): the one long-lived process there is. It was started with the passphrase (the
//! proof of `run`), and it reads `admin`, `worker`, `anchor`, `run` and `judge` commands from the terminal, each
//! going through the same `prove::require` as on a command line. The unlock window (`klatch::proof::PROCESS_WINDOW`)
//! is this process's memory, so inside it those commands do not ask again and after it they do. Nothing is written
//! to disk and no other process can use it: it is not inherited by a child, and a second `klatch` starts locked.
//!
//! It runs nothing else: no other command, no shell escape, no environment or file read of a passphrase.

use super::*;
use crate::{Cli, Cmd};
use clap::Parser;

/// The body of a single-quoted word: everything up to the closing quote.
fn read_single(chars: &mut std::str::Chars, cur: &mut String) -> std::result::Result<(), String> {
    loop {
        match chars.next() {
            Some('\'') => return Ok(()),
            Some(ch) => cur.push(ch),
            None => return Err("a ' was never closed".into()),
        }
    }
}

/// The body of a double-quoted word: everything up to the closing quote, where only `\"` and `\\` are escapes.
fn read_double(chars: &mut std::str::Chars, cur: &mut String) -> std::result::Result<(), String> {
    const NEVER_CLOSED: &str = "a \" was never closed";
    loop {
        match chars.next() {
            Some('"') => return Ok(()),
            Some('\\') => match chars.next() {
                Some(e @ ('"' | '\\')) => cur.push(e),
                Some(e) => {
                    cur.push('\\');
                    cur.push(e);
                }
                None => return Err(NEVER_CLOSED.into()),
            },
            Some(ch) => cur.push(ch),
            None => return Err(NEVER_CLOSED.into()),
        }
    }
}

/// An unquoted backslash: it escapes the one character after it.
fn read_escape(chars: &mut std::str::Chars, cur: &mut String) -> std::result::Result<(), String> {
    match chars.next() {
        Some(e) => {
            cur.push(e);
            Ok(())
        }
        None => Err("a line cannot end in a backslash".into()),
    }
}

/// Split a line into words: spaces separate, single quotes keep everything, double quotes keep everything but `\"`
/// and `\\`, and a backslash outside quotes escapes one character. An unterminated quote is an error.
pub(super) fn split_words(line: &str) -> std::result::Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut started = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            if started {
                words.push(std::mem::take(&mut cur));
                started = false;
            }
            continue;
        }
        started = true;
        match c {
            '\'' => read_single(&mut chars, &mut cur)?,
            '"' => read_double(&mut chars, &mut cur)?,
            '\\' => read_escape(&mut chars, &mut cur)?,
            c => cur.push(c),
        }
    }
    if started {
        words.push(cur);
    }
    Ok(words)
}

/// What one line of the shell does.
pub(super) enum Line {
    Nothing,
    Leave,
    Run(Vec<String>),
}

pub(super) fn read_line(line: &str) -> std::result::Result<Line, String> {
    let words = split_words(line)?;
    Ok(match words.first().map(String::as_str) {
        None => Line::Nothing,
        Some("exit" | "quit") if words.len() == 1 => Line::Leave,
        Some(_) => Line::Run(words),
    })
}

/// Run one command line (the words after `klatch`) if it is one of the five families.
fn dispatch(words: Vec<String>) -> Result<()> {
    let mut argv = vec!["klatch".to_string()];
    argv.extend(words);
    let cli = match Cli::try_parse_from(argv) {
        Ok(c) => c,
        Err(e) => {
            // help and usage errors print and the shell goes on
            crate::clap_safe::report(e);
            return Ok(());
        }
    };
    match cli.cmd {
        Cmd::Admin {
            cmd: AdminCmd::Shell,
        } => bail!("already in the shell"),
        Cmd::Admin { cmd } => super::run(cmd),
        Cmd::Worker { cmd } => crate::worker::run(cmd),
        Cmd::Anchor { cmd } => crate::anchor::run(cmd),
        Cmd::Run { cmd } => crate::run::run(cmd),
        Cmd::Judge { cmd } => crate::judge::run(cmd),
        _ => bail!("only admin, worker, anchor, run and judge commands run in the shell"),
    }
}

/// The shell reads its commands from standard input, so standard input itself must be a terminal (no fallback to
/// the controlling terminal): a pipe is refused, so a program that shares the person's terminal cannot feed it.
pub(super) fn need_a_terminal() -> Result<()> {
    // standard input and output must be THIS process's controlling terminal, not a pipe and not a pty that another
    // program holds the other end of
    if !klatch::proof::input_and_output_are_one_terminal() {
        bail!(
            "the admin shell reads its commands from the terminal and shows its answers there; standard input and output are not your terminal (run `klatch admin shell` yourself in a terminal)"
        );
    }
    Ok(())
}

/// The shell loop. The caller already holds a proof, so the window is open when this starts.
pub(super) fn run() -> Result<()> {
    println!(
        "klatch admin shell: admin, worker, anchor, run and judge commands; the passphrase is asked again when the unlock window ends; `exit` leaves"
    );
    let stdin = std::io::stdin();
    loop {
        print!("klatch> ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            println!();
            break;
        }
        match read_line(&line) {
            Ok(Line::Nothing) => {}
            Ok(Line::Leave) => break,
            Ok(Line::Run(words)) => {
                // the prompt of a command asks the person to approve exactly this line
                super::prove::set_shell_line(Some(super::prove::describe_words(&words)));
                let done = dispatch(words);
                super::prove::set_shell_line(None);
                if let Err(e) = done {
                    eprintln!("{e:#}");
                }
            }
            Err(e) => eprintln!("{e}"),
        }
    }
    klatch::proof::PROCESS_WINDOW.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        split_words(s).unwrap()
    }

    #[test]
    fn words_split_on_spaces_and_keep_quoted_text_whole() {
        assert_eq!(words("close lobby"), ["close", "lobby"]);
        assert_eq!(words("  a   b  "), ["a", "b"]);
        assert_eq!(
            words("scrub-add n 'two words' \"and more\""),
            ["scrub-add", "n", "two words", "and more"]
        );
        assert_eq!(words(r#"x "a \"b\" \\ c""#), ["x", r#"a "b" \ c"#]);
        assert_eq!(words(r"a\ b"), ["a b"]);
        assert_eq!(words("''"), [""]);
        assert!(words("").is_empty());
    }

    #[test]
    fn an_open_quote_or_a_trailing_backslash_is_an_error() {
        assert!(split_words("a 'b").is_err());
        assert!(split_words("a \"b").is_err());
        assert!(split_words("a\\").is_err());
    }

    #[test]
    fn exit_and_quit_leave_and_a_blank_line_does_nothing() {
        assert!(matches!(read_line("exit\n"), Ok(Line::Leave)));
        assert!(matches!(read_line(" quit "), Ok(Line::Leave)));
        assert!(matches!(read_line("   \n"), Ok(Line::Nothing)));
        assert!(matches!(read_line("exit now"), Ok(Line::Run(_))));
        assert!(matches!(read_line("pause"), Ok(Line::Run(_))));
    }

    #[test]
    fn the_shell_runs_only_the_five_families_and_never_itself() {
        // each of these parses as a command that is not one of the five (or is the shell) and so is refused
        for line in [
            "post r hello",
            "claim r src",
            "init",
            "doctor",
            "admin shell",
        ] {
            let w = split_words(line).unwrap();
            let err = dispatch(w).unwrap_err().to_string();
            assert!(
                err.contains("only admin, worker, anchor, run and judge")
                    || err.contains("already in the shell"),
                "{line}: {err}"
            );
        }
    }
}

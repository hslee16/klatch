//! Command-line parse errors that are safe to print on a terminal (#1797).
//!
//! clap quotes the offending text raw (`invalid value '<bytes>'`, `unexpected argument '<bytes>'`), so a hostile value
//! could set the terminal title, clear the screen or reverse the text with a bidi override. Before an error is
//! printed, every piece of text clap collected from the command line (the context it renders: the bad value, flag,
//! subcommand, the suggestions) goes through `domain::shown`. clap then renders its message, usage and styling as
//! always, so the normal text and the colours on a terminal are unchanged. Help and version output is our own static
//! text and is printed by clap unchanged. Exit codes are clap's.
use clap::builder::StyledStr;
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Error, Parser};
use klatch::domain::shown;

/// The plain text of a styled string, escaped line by line (the newlines are clap's own).
fn plain_shown(s: &StyledStr) -> StyledStr {
    let lines: Vec<String> = s.to_string().split('\n').map(shown).collect();
    StyledStr::from(lines.join("\n"))
}

/// The error with every piece of command-line text in it escaped.
fn escaped(mut e: Error) -> Error {
    let changes: Vec<(ContextKind, ContextValue)> = e
        .context()
        .filter_map(|(kind, value)| match value {
            ContextValue::String(s) => Some((kind, ContextValue::String(shown(s)))),
            ContextValue::Strings(v) => {
                Some((kind, ContextValue::Strings(v.iter().map(shown).collect())))
            }
            // a suggestion ("tip: to pass '--x' as a value, use '-- --x'") quotes the argument too; it loses clap's
            // colouring (the plain text is escaped line by line) but not its words. The usage line holds only
            // names from the command definition and is left alone.
            ContextValue::StyledStr(s) if kind != ContextKind::Usage => {
                Some((kind, ContextValue::StyledStr(plain_shown(s))))
            }
            ContextValue::StyledStrs(v) if kind != ContextKind::Usage => Some((
                kind,
                ContextValue::StyledStrs(v.iter().map(plain_shown).collect()),
            )),
            _ => None,
        })
        .collect();
    for (kind, value) in changes {
        e.insert(kind, value);
    }
    e
}

/// Every character of a rendered line that is not printable ASCII (the newline and plain space aside) as a `\u{..}`
/// escape. Unlike `shown` it leaves the backslash alone and does not cut the line, because it runs over text whose
/// context was already escaped by `shown` and over clap's own words.
fn ascii_lines(s: &StyledStr) -> String {
    s.to_string()
        .chars()
        .map(|c| match c {
            '\n' | ' ' => c.to_string(),
            c if c.is_ascii_graphic() => c.to_string(),
            c => format!("\\u{{{:x}}}", c as u32),
        })
        .collect()
}

/// The error ready to print: `Ok` is the error with its context escaped (clap prints it, colours and all). A custom
/// `value_parser` error is kept by clap as the error's source and rendered as is, outside the context, so a parser
/// that formats its input into its message would print it raw. That cannot be seen from the context, so whenever an
/// error has a source the context is escaped and then the final rendered text is reduced to printable ASCII (`Err`,
/// plain text, no colours). Nothing a parser author writes needs to remember this.
fn safe(e: Error) -> Result<Error, String> {
    let sourced = std::error::Error::source(&e).is_some();
    let e = escaped(e);
    if sourced {
        Err(ascii_lines(&e.render()))
    } else {
        Ok(e)
    }
}

/// The text of a parse error without clap's styling, as a test reads it.
#[cfg(test)]
pub fn render_error(e: Error) -> String {
    match safe(e) {
        Ok(e) => e.render().to_string(),
        Err(text) => text,
    }
}

/// Print a parse error the way clap would (help and version on stdout, errors on stderr), but escaped.
pub fn report(e: Error) {
    let help = matches!(
        e.kind(),
        ErrorKind::DisplayHelp
            | ErrorKind::DisplayVersion
            | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    );
    let _ = if help {
        e.print()
    } else {
        match safe(e) {
            Ok(e) => e.print(),
            Err(text) => {
                use std::io::Write;
                write!(std::io::stderr().lock(), "{text}")
            }
        }
    };
}

/// `Parser::parse` with the error escaped: on a parse error, print it and exit with clap's code.
pub fn parse<T: Parser>() -> T {
    match T::try_parse_from(std::env::args_os()) {
        Ok(t) => t,
        Err(e) => {
            let code = e.exit_code();
            report(e);
            std::process::exit(code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cli;
    use clap::Command as ClapDef;

    const HOSTILE: &str = "\u{1b}]0;PWN\u{7}\u{1b}[2J\r\u{8}\u{9b}2J\u{202e}\u{200b}x";

    fn err(args: &[&str]) -> String {
        let mut argv = vec!["klatch"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv) {
            Ok(_) => panic!("{args:?} parsed"),
            Err(e) => render_error(e),
        }
    }

    fn assert_clean(text: &str) {
        for c in text.chars() {
            assert!(
                c == '\n' || !c.is_control(),
                "control char {:?} in {text:?}",
                c
            );
        }
        for bad in ['\u{202e}', '\u{200b}'] {
            assert!(!text.contains(bad), "{bad:?} in {text:?}");
        }
    }

    fn assert_escaped(text: &str) {
        assert_clean(text);
        assert!(
            text.contains("\\u{1b}]0;PWN\\u{7}\\u{1b}[2J\\u{d}\\u{8}\\u{9b}2J\\u{202e}\\u{200b}x"),
            "{text:?}"
        );
    }

    #[test]
    fn a_typed_value_is_escaped() {
        let t = err(&["wait", "--timeout", HOSTILE, "lobby"]);
        assert_escaped(&t);
        assert!(t.contains("--timeout"), "{t}");
    }

    #[test]
    fn an_unknown_flag_is_escaped() {
        let flag = format!("--{HOSTILE}");
        let t = err(&["wait", &flag, "lobby"]);
        assert_escaped(&t);
        // the tip quotes the flag again and is escaped too
        assert!(
            t.contains("tip: to pass '--\\u{d}\\u{9b}2J\\u{202e}\\u{200b}x'"),
            "{t}"
        );
    }

    #[test]
    fn an_unknown_subcommand_is_escaped() {
        assert_escaped(&err(&[HOSTILE]));
    }

    #[test]
    fn an_enum_value_is_escaped() {
        let t = err(&["init", "--scope", HOSTILE]);
        assert_escaped(&t);
        assert!(t.contains("possible values: project, user, both"), "{t}");
    }

    #[test]
    fn a_missing_argument_keeps_clap_text() {
        let t = err(&["wait"]);
        assert_clean(&t);
        assert!(t.contains("<ROOMS>"), "{t}");
        assert!(t.contains("Usage: klatch wait <ROOMS>..."), "{t}");
    }

    #[test]
    fn a_missing_argument_after_a_hostile_flag_is_escaped() {
        let flag = format!("--{HOSTILE}");
        assert_escaped(&err(&[&flag]));
    }

    #[test]
    fn a_plain_error_reads_as_clap_wrote_it() {
        let t = err(&["wait", "--timeout", "abc", "lobby"]);
        assert!(
            t.starts_with("error: invalid value 'abc' for '--timeout <TIMEOUT>': invalid digit found in string\n"),
            "{t}"
        );
        assert!(t.ends_with("For more information, try '--help'.\n"), "{t}");
    }

    #[test]
    fn every_kind_of_collected_text_is_escaped_but_the_usage_line() {
        let mut e = Error::new(ErrorKind::InvalidValue);
        e.insert(ContextKind::Custom, ContextValue::String(HOSTILE.into()));
        e.insert(
            ContextKind::ValidValue,
            ContextValue::Strings(vec![HOSTILE.into(), "ok".into()]),
        );
        e.insert(
            ContextKind::InvalidArg,
            ContextValue::StyledStr(HOSTILE.to_string().into()),
        );
        e.insert(
            ContextKind::Suggested,
            ContextValue::StyledStrs(vec![HOSTILE.to_string().into()]),
        );
        e.insert(
            ContextKind::Usage,
            ContextValue::StyledStr("Usage: \u{1b}[1mklatch\u{1b}[0m".to_string().into()),
        );
        let e = escaped(e);
        let all = format!(
            "{:?}",
            e.context().map(|(_, v)| v.to_string()).collect::<Vec<_>>()
        );
        assert!(
            !all.contains('\u{202e}') && !all.contains('\u{200b}'),
            "{all}"
        );
        for kind in [
            ContextKind::Custom,
            ContextKind::ValidValue,
            ContextKind::InvalidArg,
            ContextKind::Suggested,
        ] {
            let text = e.get(kind).unwrap().to_string();
            assert!(text.contains("\\u{202e}\\u{200b}x"), "{kind:?}: {text}");
        }
        let usage = e.get(ContextKind::Usage).unwrap().to_string();
        assert!(usage.contains("klatch"), "{usage}");
    }

    /// A throwaway command whose parser echoes its input into the error, the case clap keeps as the error source.
    fn echoing(args: &[&str]) -> Error {
        let cmd = ClapDef::new("t").arg(
            clap::Arg::new("n")
                .long("n")
                .value_parser(|s: &str| -> Result<String, String> { Err(format!("bad {s}")) }),
        );
        let mut argv = vec!["t"];
        argv.extend_from_slice(args);
        cmd.try_get_matches_from(argv).unwrap_err()
    }

    #[test]
    fn an_echoing_value_parser_error_is_escaped() {
        let e = echoing(&["--n", HOSTILE]);
        assert!(std::error::Error::source(&e).is_some());
        let t = render_error(e);
        assert_escaped(&t);
        // clap strips the terminal sequences itself when it renders the source; the rest is escaped
        assert!(
            t.contains(": bad \\u{d}\\u{9b}2J\\u{202e}\\u{200b}x\n"),
            "{t}"
        );
    }

    #[test]
    fn an_echoing_value_parser_error_in_the_equals_form_is_escaped() {
        let arg = format!("--n={HOSTILE}");
        assert_escaped(&render_error(echoing(&[&arg])));
    }

    #[test]
    fn a_plain_value_parser_error_keeps_its_text() {
        let t = render_error(echoing(&["--n", "abc"]));
        assert!(
            t.starts_with("error: invalid value 'abc' for '--n <n>': bad abc\n"),
            "{t}"
        );
    }

    #[test]
    fn a_lone_escape_in_an_echoing_error_is_escaped() {
        let t = render_error(echoing(&["--n", "a\u{1b}b\u{202e}\u{200b}"]));
        assert_clean(&t);
        assert!(t.contains("bad a"), "{t}");
        assert!(t.contains("\\u{202e}\\u{200b}\n"), "{t}");
    }
}

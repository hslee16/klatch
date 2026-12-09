//! `klatch admin recover` never takes the recovery code (the store key) as a command-line argument (#2246): any
//! local user can read a command line with `ps`, and the shell history keeps it. The code comes from the terminal
//! (hidden) or from standard input, and the old argument form is refused without echoing what was given.
mod common;

use common::admin::*;
use common::pty::*;
use common::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// A home whose store key is gone from the keystore, so `recover` runs without the passphrase.
fn home_with_lost_key() -> (Home, String) {
    let h = Home::new();
    let code = recovery_code_of(&h);
    std::fs::remove_dir_all(h.0.join("keys")).unwrap();
    std::fs::create_dir(h.0.join("keys")).unwrap();
    (h, code)
}

#[test]
fn the_code_given_as_an_argument_is_refused_and_never_echoed() {
    let (h, code) = home_with_lost_key();
    let shapes: Vec<Vec<String>> = vec![
        vec!["recover".into(), code.clone()],
        vec![
            "recover".into(),
            "--label".into(),
            "x".into(),
            "--".into(),
            code.clone(),
        ],
        // a code split over words, as the old form allowed
        code.split('-')
            .map(String::from)
            .fold(vec!["recover".to_string()], |mut v, w| {
                v.push(w);
                v
            }),
    ];
    for args in shapes {
        let r = run_on_pty(klatch_in(&h, &args), &["recover"]);
        assert!(!r.ok(), "{args:?} was accepted:\n{}", r.text);
        assert_has(&r.text, &["standard input"]);
        for part in code.split('-').filter(|p| p.len() > 3) {
            assert!(
                !r.text.contains(part),
                "{args:?} echoed part of the code:\n{}",
                r.text
            );
        }
        // nothing was done: the key is still missing
        assert!(
            files_under(&h.0.join("keys")).is_empty(),
            "{args:?} changed the keystore"
        );
    }
}

#[test]
fn the_code_on_standard_input_works() {
    let (h, code) = home_with_lost_key();
    let r = run_on_pty_piped(admin_cmd(&h, &["recover"]), &["recover"], &code);
    assert!(r.ok(), "{}", r.text);
    assert_has(&r.text, &["the key is back"]);
    assert!(!r.text.contains(&code), "the code was echoed:\n{}", r.text);
    // and the store opens again, with its passphrase
    let after = h.admin(&["lease-cap", "100"], &[]);
    assert!(after.ok(), "{}", after.text);
}

#[test]
fn the_code_typed_at_the_terminal_works_and_is_not_shown() {
    let (h, code) = home_with_lost_key();
    let r = run_on_pty(admin_cmd(&h, &["recover"]), &[&code, "recover"]);
    assert!(r.ok(), "{}", r.text);
    assert_has(&r.text, &["the key is back"]);
    assert!(!r.text.contains(&code), "the code was echoed:\n{}", r.text);
}

#[test]
fn a_wrong_code_on_standard_input_is_refused_without_echo() {
    let (h, _code) = home_with_lost_key();
    let wrong = "KLATCH-ZZZZ-ZZZZ-ZZZZ";
    let r = run_on_pty_piped(admin_cmd(&h, &["recover"]), &["recover"], wrong);
    assert!(!r.ok(), "{}", r.text);
    assert!(!r.text.contains("ZZZZ"), "{}", r.text);
}

/// A refused code is called a wrong recovery code on `recover`: no passphrase was asked for (#2551). The wrong one is
/// the well formed code of another store; the other is a line too long to be any code.
#[test]
fn a_refused_code_is_not_reported_as_a_wrong_passphrase() {
    let (h, _code) = home_with_lost_key();
    let other = recovery_code_of(&Home::new());
    let too_long = "Z".repeat(5000);
    let typed = run_on_pty(admin_cmd(&h, &["recover"]), &[&other, "recover"]);
    let piped = run_on_pty_piped(admin_cmd(&h, &["recover"]), &["recover"], &other);
    let overlong = run_on_pty_piped(admin_cmd(&h, &["recover"]), &["recover"], &too_long);
    for r in [typed, piped, overlong] {
        assert!(!r.ok(), "{}", r.text);
        assert_has(&r.text, &["Error: wrong recovery code; nothing was done"]);
        assert!(!r.text.contains("wrong passphrase"), "{}", r.text);
    }
}

#[test]
fn no_code_on_standard_input_says_how_to_give_it() {
    let (h, _code) = home_with_lost_key();
    let r = run_on_pty_piped(admin_cmd(&h, &["recover"]), &["recover"], "");
    assert!(!r.ok(), "{}", r.text);
    assert_has(&r.text, &["recovery code"]);
}

/// The command lines of every process on the machine, as `ps` shows them to any user.
fn command_lines() -> String {
    let o = std::process::Command::new("ps")
        .args(["-axww", "-o", "command="])
        .output()
        .expect("ps runs");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// `cmd` with its standard input a pipe that carries `code` after `delay` seconds, so the process is alive and waiting
/// on standard input while the sampler looks at it (the code travels in the environment of the wrapper, never argv).
fn with_delayed_stdin(cmd: std::process::Command, code: &str, delay: u32) -> std::process::Command {
    let mut sh = std::process::Command::new("sh");
    sh.arg("-c")
        .arg(format!(
            "(sleep {delay}; printf '%s\\n' \"$PLANTED_CODE\") | \"$0\" \"$@\""
        ))
        .arg(cmd.get_program())
        .args(cmd.get_args());
    for (k, v) in cmd.get_envs() {
        match v {
            Some(v) => sh.env(k, v),
            None => sh.env_remove(k),
        };
    }
    sh.env("PLANTED_CODE", code);
    sh
}

#[test]
fn the_argv_of_the_running_process_never_holds_the_code() {
    let (h, code) = home_with_lost_key();
    let stop = AtomicBool::new(false);
    let (leaked, saw_recover) = std::thread::scope(|s| {
        let sampler = s.spawn(|| {
            let (mut leaked, mut saw) = (false, false);
            while !stop.load(Ordering::Relaxed) {
                for line in command_lines().lines() {
                    if line.contains(&code) {
                        leaked = true;
                    }
                    if line.contains("klatch") && line.contains("admin recover") {
                        saw = true;
                    }
                }
            }
            (leaked, saw)
        });
        // the process waits a full second for its standard input, so it is there to be seen
        let r = run_on_pty(
            with_delayed_stdin(admin_cmd(&h, &["recover"]), &code, 2),
            &["recover"],
        );
        stop.store(true, Ordering::Relaxed);
        assert!(r.ok(), "{}", r.text);
        sampler.join().unwrap()
    });
    assert!(!leaked, "the recovery code showed in a command line");
    assert!(
        saw_recover,
        "the sampler never saw the process, so it proved nothing"
    );
}

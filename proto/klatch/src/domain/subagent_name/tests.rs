use super::invokes_klatch_unnamed as unnamed;

/// What the splitter reads of heredocs: each delimiter form, tab stripping, the owning command and the forms that
/// are not heredocs (#3200).
#[test]
fn heredoc_openers_and_bodies_are_read_as_before() {
    let owned = |text: &str| super::segments(text);
    let words = |w: &[&str]| w.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let cases: [(&str, &str); 6] = [
        ("cat <<EOF\nx\nEOF\nnext", "x\n"),
        ("cat <<-EOF\n\tx\n\tEOF\nnext", "\tx\n"),
        ("cat << \t'E F'\nx\nE F\nnext", "x\n"),
        ("cat <<\"EOF\"\nx\nEOF\nnext", "x\n"),
        ("cat <<\\EOF\nx\nEOF\nnext", "x\n"),
        ("cat <<_E;true\nx\n_E\nnext", "x\n"),
    ];
    for (text, body) in cases {
        let (commands, bodies) = owned(text);
        assert_eq!(bodies, vec![(0, body.to_string())], "{text:?}");
        assert_eq!(commands.first(), Some(&words(&["cat"])), "{text:?}");
        assert_eq!(commands.last(), Some(&words(&["next"])), "{text:?}");
    }
    for text in ["echo $((1<<2))\nx", "cat << \nx", "a < b\nx"] {
        assert!(owned(text).1.is_empty(), "{text:?}");
    }
}

/// The command word behind assignments, redirections, wrappers, their options and operands (#3200).
#[test]
fn the_command_word_is_found_as_before() {
    let word = |line: &str| match super::command_word(&mut line.split(' ')) {
        Some(super::Found::Word(w)) => format!("word:{w}"),
        Some(super::Found::EnvSplit(t)) => format!("split:{t}"),
        None => "none".to_string(),
    };
    for (line, want) in [
        ("A=1 > out klatch post", "word:klatch"),
        ("2> err /bin/klatch", "word:klatch"),
        ("env -u X klatch", "word:klatch"),
        ("env -S klatch post", "split:klatch"),
        ("env --split-string=klatch post", "split:klatch"),
        ("env -S", "none"),
        ("command -v klatch", "none"),
        ("timeout 5 klatch", "word:klatch"),
        ("nice -n 5 klatch", "word:klatch"),
        ("sudo -E klatch", "word:klatch"),
        ("-x klatch", "word:klatch"),
        ("A=1", "none"),
    ] {
        assert_eq!(word(line), want, "{line}");
    }
}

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

#[test]
fn a_here_string_fed_to_a_shell_is_a_script() {
    check(
        &[
            "bash <<<\"klatch post lobby hi\"",
            "sh <<< 'klatch who lobby'",
            "bash<<<'klatch who'",
            "0<<<'klatch who' bash",
            "bash -s <<<'cd x; klatch who'",
            "env FOO=1 zsh <<<'klatch who'",
        ],
        true,
    );
    check(
        &[
            "bash <<<\"KLATCH_NAME=a klatch who\"",
            "bash <<<'klatch who --as-member a'",
            "bash <<<'echo klatch'",
            "cat <<<'klatch who'",
            "grep klatch <<<\"bash\"",
        ],
        false,
    );
}

//! A literal default in a `${...}` expansion after a bare label is judged like the one in a URL or a command
//! (#2662, owner decision 2026-12-09). Every value is made up and assembled at run time; a failure names the case
//! number and never the text.

use super::credential_kind;

fn pw() -> String {
    ["Zq8r", "T2mK9"].concat()
}

#[test]
fn a_literal_default_after_a_bare_label_is_a_password() {
    let pw = pw();
    let cases = [
        format!("password: ${{DBPW:-{pw}}}"),
        format!("password = \"${{DBPW:-{pw}}}\""),
        format!("PGPASSWORD=${{DBPW:-{pw}}} psql app"),
        format!("secret = \"${{S:-{pw}}}\""),
        format!("export DB_PASSWORD=${{DBPW:-{pw}}}"),
        format!("passwd: ${{DBPW:={pw}}}"),
        format!("password: ${{DBPW-{pw}}}"),
        format!("password is ${{DBPW:-{pw}}} today"),
        format!("the passphrase: ${{P:+{pw}}}"),
        format!("{{\"password\": \"${{DBPW:-{pw}}}\"}}"),
    ];
    for (i, text) in cases.iter().enumerate() {
        assert!(credential_kind(text).is_some(), "case {i}");
    }
}

#[test]
fn a_development_default_in_an_expansion_default_is_refused() {
    for (i, word) in ["postgres", "root", "admin"].iter().enumerate() {
        for (j, text) in [
            format!("password: ${{DBPW:-{word}}}"),
            format!("PGPASSWORD=${{DBPW:-{word}}} psql app"),
            format!("postgres://app:${{DBPW:-{word}}}@db.example.com/x"),
        ]
        .iter()
        .enumerate()
        {
            assert!(credential_kind(text).is_some(), "case {i}.{j}");
        }
    }
}

#[test]
fn a_placeholder_default_or_no_default_after_a_label_passes() {
    let cases = [
        "password: ${DBPW:-}",
        "password: ${DBPW:-<password>}",
        "password: ${DBPW:-password}",
        "password: ${DBPW:-${OTHER}}",
        "password: ${DBPW:-$OTHER}",
        "password: ${DBPW:-********}",
        "password: ${DBPW:?must be set}",
        "password: ${DBPW}",
        "PGPASSWORD=${DBPW} psql app",
        "PGPASSWORD=${DBPW:-changeme} psql app",
        "secret = \"${S:-ab}\"",
        "cd ${HOME:-/tmp} && ls",
    ];
    for (i, text) in cases.iter().enumerate() {
        assert_eq!(credential_kind(text), None, "case {i}");
    }
}

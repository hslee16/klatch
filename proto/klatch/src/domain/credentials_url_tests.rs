//! A URL password written as a reference that holds a label word is not a labelled secret (#2514), and a literal
//! password in the same position still is. Every value here is made up and assembled at run time.

use super::credential_kind;

/// A made-up value that reads as a password.
fn literal() -> String {
    ["Zq8", "rT2v", "K9mLw"].concat()
}

/// The sample connection line with `part` between the user and the host.
fn url(part: &str) -> String {
    format!("postgres://app:{part}@db.example.com/x")
}

fn refused(cases: &[String]) {
    let missed: Vec<&String> = cases
        .iter()
        .filter(|t| credential_kind(t).is_none())
        .collect();
    assert!(missed.is_empty(), "accepted: {missed:#?}");
}

fn accepted(cases: &[String]) {
    let flagged: Vec<(&String, &str)> = cases
        .iter()
        .filter_map(|t| credential_kind(t).map(|k| (t, k)))
        .collect();
    assert!(flagged.is_empty(), "refused: {flagged:#?}");
}

#[test]
fn a_url_password_that_is_a_reference_with_a_label_word_passes() {
    let mut cases = Vec::new();
    for reference in [
        "${DB_PASSWORD:-}",
        "${DB_PASSWORD-}",
        "${DB_PASSWORD:?}",
        "${db_password:=}",
        "${APP_SECRET:+}",
        "$DB_PASSWORD!",
        "$PGPASSWORD!!",
        "$APP_SECRET*",
        "$DB_PASSWORD=",
        "$config['password']",
        "$config[\"password\"]",
        "$_ENV['DB_PASSWORD']",
        "$cfg[db][password]",
    ] {
        cases.push(url(reference));
        cases.push(format!("DATABASE_URL={}", url(reference)));
        cases.push(format!("redis://:{reference}@cache.example.net:6379"));
        cases.push(format!(
            "postgres://${{DB_USER}}:{reference}@${{DB_HOST}}/x"
        ));
        cases.push(format!("set it to \"{}\", then restart", url(reference)));
        cases.push(format!("password: {}", url(reference)));
    }
    cases.push("postgres://password:$DB_PASSWORD!@[2001:db8::1]:5432/x".into());
    cases.push("postgres://app:$DB_PASSWORD!@db.example.com".into());
    accepted(&cases);
}

#[test]
fn a_literal_in_or_beside_the_reference_is_still_refused() {
    let made_up = literal();
    let mut cases: Vec<String> = [
        // A default or message that is itself text.
        format!("${{DB_PASSWORD:-{made_up}}}"),
        format!("${{DB_PASSWORD:={made_up}}}"),
        format!("${{DB_PASSWORD:?{made_up}}}"),
        // More after the reference.
        format!("${{DB_PASSWORD:-}}{made_up}"),
        format!("$DB_PASSWORD!{made_up}"),
        "$DB_PASSWORD!!!!".to_string(),
        format!("$config['password']{made_up}"),
        format!("$config['password'].{made_up}"),
        // Not a whole reference.
        format!("$config['password={made_up}']"),
        format!("$config['password {made_up}']"),
        "$config['password\"]".to_string(),
        "$config['password'".to_string(),
        // A mixed or lower case name with marks may be a password someone made up (see #2351).
        "$tr0ng_Pass!".to_string(),
        "$super_secret!".to_string(),
        // A second `@`: what follows the reference is part of the password.
        format!("${{DB_PASSWORD:-}}@{made_up}"),
        format!("$DB_PASSWORD!@{made_up}"),
        format!("$config['password']@{made_up}#"),
    ]
    .iter()
    .map(|part| url(part))
    .collect();
    // What follows `@` is not a host.
    cases.push(format!("postgres://app:$DB_PASSWORD!@{made_up}!x9"));
    // Not in a URL's user info.
    cases.push("app $DB_PASSWORD!@db.example.com/x".into());
    cases.push("see https://example.com/a:$DB_PASSWORD!@b9.example".into());
    refused(&cases);
}

#[test]
fn a_secret_elsewhere_in_the_same_text_is_still_found() {
    let made_up = literal();
    let safe = url("${DB_PASSWORD:-}");
    refused(&[
        format!("{safe}?password={made_up}"),
        format!("{safe} password: {made_up}"),
        format!("password is {made_up} for {safe}"),
        format!("{safe}\nPGPASSWORD={made_up}"),
        format!("{safe} {}", url(&made_up)),
        // The reference taken out must not close a template opened before it.
        format!("{{{{ password: {made_up} {safe}"),
    ]);
}

#[test]
fn text_of_its_own_after_a_braced_reference_is_a_password() {
    let made_up = literal();
    refused(&[
        url(&format!("${{DB_PASSWORD}}{made_up}")),
        url(&format!("${{A}}-${{B}}{made_up}")),
        url(&format!("${{A}}{made_up}${{B}}")),
        url(&format!("${{A}}${{B:-{made_up}}}")),
        url(&format!("${{A:-${{B}}}}{made_up}")),
        format!("curl -u app:${{PW}}{made_up} https://example.com"),
        format!("mysqldump tool --password=${{PW}}{made_up}"),
    ]);
}

#[test]
fn a_braced_reference_with_only_separators_or_short_marks_passes() {
    accepted(&[
        url("${A}"),
        url("${A}-${B}"),
        url("${A}_v2"),
        url("${A}!"),
        url("${A:-${B}}"),
        url("${A}-password"),
        "mysql tool --password=${PW}; echo done".to_string(),
    ]);
}

#[test]
fn a_reference_user_does_not_hide_a_password_with_a_question_mark_or_hash() {
    let made_up = literal();
    let mut cases = Vec::new();
    for user in ["${DB_USER}", "$DB_USER", "app-${ENV}", "${U:-app}"] {
        for mark in ["?", "#"] {
            cases.push(format!(
                "postgres://{user}:{made_up}{mark}x@db.example.com/x"
            ));
        }
    }
    refused(&cases);
    accepted(&[
        "https://${HOST}:${PORT}?email=a@example.com".to_string(),
        "https://${HOST}:8080?email=a@example.com".to_string(),
        "http://db:${PORT}?user=a@example.com".to_string(),
        "postgres://${DB_USER}:${DB_PASSWORD}@db.example.com/x".to_string(),
    ]);
}

#[test]
fn text_after_a_braced_reference_that_follows_a_label_is_a_password() {
    let made_up = literal();
    refused(&[
        format!("password: ${{DB_PASSWORD}}{made_up}"),
        format!("DB_PASSWORD=${{X}}-{made_up}"),
    ]);
    accepted(&[
        "password: ${DB_PASSWORD}".to_string(),
        "Password=${DB_PASS};Server=db01.example.com;Port=5432".to_string(),
        "password: ${PREFIX}-password".to_string(),
        "secret: ${ROOT}/prod/db01/key".to_string(),
    ]);
}

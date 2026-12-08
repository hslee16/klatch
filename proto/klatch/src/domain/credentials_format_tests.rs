//! Formats the scanner missed and real passwords it read as placeholders (#2351). Every value here is made up and
//! assembled at run time, so no scanner sees a literal credential in the source.

use super::credential_kind;

fn j(parts: &[&str]) -> String {
    parts.concat()
}

fn hex(len: usize) -> String {
    "0123456789abcdef".chars().cycle().take(len).collect()
}

fn mixed(len: usize) -> String {
    "Zq8rT2vK9mLw4xP7nB3c".chars().cycle().take(len).collect()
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
fn a_cloud_secret_field_is_recognised() {
    let key = j(&["wJalrXUtnFEMI", "/K7MDENG/", "bPxRfiCYFAKEKEY"]);
    refused(&[
        format!("aws_secret_access_key = {key}"),
        format!("AWS_SECRET_ACCESS_KEY={key}"),
        format!("{{\"SecretAccessKey\": \"{key}\"}}"),
        format!(
            "DefaultEndpointsProtocol=https;AccountName=demo;AccountKey={}==",
            mixed(86)
        ),
    ]);
}

#[test]
fn a_password_variable_that_ends_a_longer_name_is_recognised() {
    let pw = j(&["s3cret", "Value99"]);
    refused(&[
        format!("PGPASSWORD={pw} psql -h db.example.org app"),
        format!("PGPASSWORD='{pw}' psql app"),
        format!("MYSQL_PWD={pw} mysql -u root"),
        format!("export SSHPASSWORD={pw}"),
        format!("OAUTHSECRET=\"{pw}\""),
    ]);
}

#[test]
fn a_password_that_only_starts_like_a_placeholder_is_recognised() {
    let tail = j(&["up3rS3", "cret!x"]);
    let mut cases = vec![
        format!("password: ${tail}"),
        format!("postgres://app:${tail}@db.example.com/x"),
        format!("psql --password=$!{tail} app"),
    ];
    for opener in ["<", "{", "[", "*"] {
        cases.push(format!("password: {opener}{tail}"));
        cases.push(format!("postgres://app:{opener}{tail}@db.example.com/x"));
    }
    refused(&cases);
}

#[test]
fn references_and_masks_are_still_placeholders() {
    let mut cases = Vec::new();
    for value in [
        "$DB_PASSWORD",
        "$dbPassword",
        "$db_password2",
        "$DB_PASSWORD!",
        "${DB_PASSWORD}",
        "${DB_PASSWORD:-}",
        "$(cat",
        "$env:DB_PASSWORD",
        "$config['password']",
        "$this->password1",
        "$settings.password2",
        "$HOME/.pgpass2",
        "$PREFIX-suffix1",
        "<db-password>",
        "<DB_PASSWORD_2>",
        "<your",
        "<pw>&user=app1",
        "{password}",
        "{0}-{1}-{2}",
        "{{vault:db1}}",
        "{\"name\":\"db1\",",
        "[REDACTED]",
        "[\"first1\",",
        "[0].value12",
        "*default_password",
        "*dbpass12",
        "*optional*",
        "********ab12",
        "**hidden**",
    ] {
        cases.push(format!("password: {value}"));
        // In a URL, three of these were refused before #2351: the label rules read the name inside the reference.
        if !["$DB_PASSWORD!", "${DB_PASSWORD:-}", "$config['password']"].contains(&value) {
            cases.push(format!("postgres://app:{value}@db.example.com/x"));
        }
    }
    cases.push("${PGPASSWORD}@host:5432/db1 is the shape".into());
    cases.push("PGPASSWORD=$DB_PASSWORD psql app".into());
    cases.push("PGPASSWORD=\"${DB_PASSWORD}\" psql app".into());
    accepted(&cases);
}

#[test]
fn words_that_end_in_a_label_are_not_labels() {
    accepted(&[
        "PWD=/Users/someone/project2".into(),
        "OLDPWD=/srv/app-v2.1".into(),
        "bypass=route-through-2026".into(),
        "compass=north-by-2026".into(),
        "hasPassword=false".into(),
        "if oldPassword==newPassword1 then".into(),
        "PGPASSWORD= is read from the environment (see item-12)".into(),
        "PGPASSWORD=\nnext-line-2026-12".into(),
        "set PGPASSWORD before psql 16.2".into(),
        "MYSQL_PWD is deprecated in 8.0".into(),
        "secret_access_key: process.env.AWS_SECRET_ACCESS_KEY".into(),
        "SecretAccessKey: !GetAtt DeployKey.SecretAccessKey".into(),
        "AccountKey=<your key>".into(),
        "the AccountKey=... part of the connection string".into(),
    ]);
}

#[test]
fn a_hex_key_assigned_to_a_token_or_api_key_is_recognised() {
    refused(&[
        format!("DATADOG_API_KEY={}", hex(32)),
        format!("token: {}", hex(40)),
        format!("{{\"token\": \"{}\"}}", hex(64)),
        format!("apikey = '{}'", hex(32)),
    ]);
}

#[test]
fn hashes_and_ids_that_are_not_assigned_to_a_token_pass() {
    accepted(&[
        format!("the token {} is the commit that changed it", hex(40)),
        format!("commit: {}", hex(40)),
        format!("token count for sha {}", hex(40)),
        format!("token: {}", hex(31)),
        format!("token: {}-{}", hex(32), "suffix"),
        format!("token: {}", "0".repeat(32)),
        format!("tokenizer: {}", hex(40)),
        "token: 123e4567-e89b-12d3-a456-426614174000".into(),
        "api_key: ${API_KEY}".into(),
    ]);
}

#[test]
fn a_bearer_or_basic_header_in_any_case_is_recognised() {
    // base64 of admin:hunter2hunter2
    let basic = j(&["YWRtaW46aHVu", "dGVyMmh1bnRlcjI="]);
    refused(&[
        format!("authorization: bearer {}", mixed(32)),
        format!("AUTHORIZATION: BEARER {}", mixed(32)),
        format!("authorization: bearer {}", "abcdefgh".repeat(4)),
        format!("use bearer {}", mixed(32)),
        format!("Authorization: Basic {basic}"),
        format!("authorization: basic {basic}"),
        format!("{{\"Authorization\": \"Basic {basic}\"}}"),
        format!("curl -H 'Proxy-Authorization: Basic {basic}' x"),
    ]);
}

#[test]
fn prose_about_bearer_and_basic_passes() {
    accepted(&[
        "the bearer internationalization-notes are long".into(),
        "a bearer of bad news".into(),
        "Basic understanding of authorization is assumed".into(),
        "authorization: basic authentication-is-disabled".into(),
        "Authorization: Basic <base64 of user:password>".into(),
        // base64 of user:password and of helloworldhello
        "Authorization: Basic dXNlcjpwYXNzd29yZA==".into(),
        "Authorization: Basic aGVsbG93b3JsZGhlbGxv".into(),
        "Basic YWRtaW46aHVudGVy is not in a header".into(),
    ]);
}

#[test]
fn the_added_vendor_prefixes_are_recognised() {
    for (parts, len, kind) in [
        (["glp", "at-"], 20, "a GitLab token"),
        (["xapp", "-1-"], 24, "a Slack token"),
        (["xox", "a-2-"], 24, "a Slack token"),
        (["xox", "r-"], 24, "a Slack token"),
        (["xox", "s-"], 24, "a Slack token"),
        (["gh", "r_"], 36, "a GitHub token"),
        (["h", "f_"], 34, "a Hugging Face token"),
        (["ya", "29."], 40, "a Google access token"),
    ] {
        let text = format!("use {}{}", j(&parts), mixed(len));
        assert_eq!(credential_kind(&text), Some(kind), "{text:?}");
        let short = format!("use {}{}", j(&parts), mixed(6));
        assert_eq!(credential_kind(&short), None, "{short:?}");
    }
    accepted(&[
        "the hf_hub_download_with_a_very_long_function_name call".into(),
        "see xapp-settings-for-the-dashboard".into(),
    ]);
}

/// The text with every ASCII graphic character as its full-width form.
fn wide(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '!'..='~' => char::from_u32(c as u32 - '!' as u32 + 0xFF01).unwrap_or(c),
            _ => c,
        })
        .collect()
}

#[test]
fn a_shape_written_in_full_width_letters_is_recognised() {
    let aws = j(&["AK", "IA", "1234567890ABCDEF"]);
    refused(&[
        format!("{}{}", wide(&aws[..4]), &aws[4..]),
        format!("key {} here", wide(&aws)),
        wide(&j(&["gh", "p_", &mixed(36)])),
    ]);
    accepted(&[
        wide("AKIA is the prefix of an AWS key"),
        "日本語の説明（ＡＷＳ）です。".into(),
    ]);
}

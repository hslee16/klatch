//! #1796: every flag family that names a path prints it escaped. Each test drives the real error or log message builder
//! with a path holding an escape sequence, a bidi override and a zero width character.

#[cfg(feature = "remote-listeners")]
use crate::tls_crl::Stage;
use std::path::{Path, PathBuf};

pub(crate) const NASTY: &str = "no\u{1b}]0;PWN\u{7}\u{202e}dir\u{200b}s";

/// The escaped form of the nasty part, as `shown` writes it.
const ESCAPED: &str = "no\\u{1b}]0;PWN\\u{7}\\u{202e}dir\\u{200b}s";

pub(crate) fn nasty_in(dir: &Path) -> PathBuf {
    dir.join(NASTY)
}

fn nasty_gone() -> PathBuf {
    PathBuf::from("/nonexistent-klatch-1796").join(NASTY)
}

pub(crate) fn clean(text: &str) {
    assert!(
        !text.chars().any(char::is_control),
        "a control character is printed: {text:?}"
    );
    assert!(
        !text.contains('\u{202e}') && !text.contains('\u{200b}'),
        "a bidi or zero width character is printed: {text:?}"
    );
    assert!(
        text.contains(ESCAPED),
        "the escaped form is missing: {text}"
    );
}

pub(crate) fn err(r: anyhow::Result<impl Sized>) -> String {
    format!("{:#}", r.err().expect("an error"))
}

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("kl1796-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_helper_escapes_and_leaves_a_plain_path_alone() {
    clean(&crate::shown_path::shown_path(&nasty_gone()));
    assert_eq!(
        crate::shown_path::shown_path(Path::new("/tmp/a b/c.sock")),
        "/tmp/a b/c.sock"
    );
}

// --socket

#[test]
fn socket_directory_problems_are_escaped() {
    clean(&crate::daemon::directory_problem(&nasty_gone(), 1, 0o700, 2).unwrap());
    clean(&crate::daemon::directory_problem(&nasty_gone(), 2, 0o777, 2).unwrap());
}

#[test]
fn a_missing_socket_directory_is_escaped() {
    clean(&err(crate::daemon::checked_directory(
        &nasty_gone().join("s.sock"),
    )));
}

#[test]
fn a_socket_that_cannot_be_bound_is_escaped() {
    clean(&err(crate::daemon::bind(&nasty_gone())));
}

#[test]
fn the_listening_line_is_escaped() {
    clean(&crate::daemon::listening_line(&nasty_gone(), 4));
}

// --webhook-secret-file

#[test]
fn webhook_secret_file_errors_are_escaped() {
    use std::os::unix::fs::PermissionsExt;
    let none = |_: &str| None;
    let load = |p: &Path| crate::webhook::Secret::load(Some(p), None, &none);
    clean(&err(load(&nasty_gone())));
    let s = Scratch::new("hook");
    let big = nasty_in(&s.0);
    std::fs::write(&big, vec![b'a'; 5000]).unwrap();
    clean(&err(load(&big)));
    let open = s.0.join(format!("open-{NASTY}"));
    std::fs::write(&open, b"secret").unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o644)).unwrap();
    clean(&err(load(&open)));
    let empty = s.0.join(format!("empty-{NASTY}"));
    std::fs::write(&empty, b"\n").unwrap();
    std::fs::set_permissions(&empty, std::fs::Permissions::from_mode(0o600)).unwrap();
    clean(&err(load(&empty)));
    let unreadable = s.0.join(format!("unreadable-{NASTY}"));
    std::fs::write(&unreadable, b"secret").unwrap();
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o200)).unwrap();
    clean(&err(load(&unreadable)));
}

// --tls-cert, --tls-key, --tls-client-ca, --tls-client-intermediates

#[cfg(feature = "remote-listeners")]
#[test]
fn tls_pem_file_errors_are_escaped() {
    use std::os::unix::fs::PermissionsExt;
    clean(&err(crate::tls::read_key(&nasty_gone())));
    clean(&err(crate::tls::read_certs(
        &nasty_gone(),
        "certificate file",
    )));
    clean(&err(crate::tls::client_roots(&nasty_gone())));
    clean(&err(crate::tls::read_intermediates_as(&nasty_gone(), 0)));
    let s = Scratch::new("pem");
    // present but not PEM / no certificate, with the right mode
    let junk = nasty_in(&s.0);
    std::fs::write(
        &junk,
        b"-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    std::fs::set_permissions(&junk, std::fs::Permissions::from_mode(0o600)).unwrap();
    clean(&err(crate::tls::read_certs(&junk, "certificate file")));
    clean(&err(crate::tls::client_roots(&junk)));
    clean(&err(crate::tls::read_key(&junk)));
    let blank = s.0.join(format!("blank-{NASTY}"));
    std::fs::write(&blank, b"nothing here\n").unwrap();
    std::fs::set_permissions(&blank, std::fs::Permissions::from_mode(0o600)).unwrap();
    clean(&err(crate::tls::read_certs(&blank, "certificate file")));
    clean(&err(crate::tls::read_intermediates_as(
        &blank,
        crate::tls::euid(),
    )));
    // valid PEM framing around bytes rustls cannot use as a CA certificate
    let odd = s.0.join(format!("odd-{NASTY}"));
    std::fs::write(
        &odd,
        b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    std::fs::set_permissions(&odd, std::fs::Permissions::from_mode(0o600)).unwrap();
    clean(&err(crate::tls::client_roots(&odd)));
    // a symbolic link and a mode that is too open
    let link = s.0.join(format!("link-{NASTY}"));
    std::os::unix::fs::symlink(&blank, &link).unwrap();
    clean(&err(crate::tls::read_certs(&link, "certificate file")));
    let open = s.0.join(format!("open-{NASTY}"));
    std::fs::write(&open, b"x").unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o666)).unwrap();
    clean(&err(crate::tls::read_certs(&open, "certificate file")));
    clean(&err(crate::tls::read_key(&open)));
}

// --tls-client-crl

#[cfg(feature = "remote-listeners")]
#[test]
fn tls_crl_file_errors_are_escaped() {
    use std::os::unix::fs::PermissionsExt;
    let read = |p: &Path| {
        crate::tls_crl::read_crls_as(p, &[], None, 1_000, Stage::Start, crate::tls::euid())
    };
    clean(&err(read(&nasty_gone())));
    let s = Scratch::new("crl");
    let empty = nasty_in(&s.0);
    std::fs::write(&empty, b"").unwrap();
    std::fs::set_permissions(&empty, std::fs::Permissions::from_mode(0o600)).unwrap();
    clean(&err(read(&empty)));
    let junk = s.0.join(format!("junk-{NASTY}"));
    std::fs::write(
        &junk,
        b"-----BEGIN X509 CRL-----\n!!!\n-----END X509 CRL-----\n",
    )
    .unwrap();
    std::fs::set_permissions(&junk, std::fs::Permissions::from_mode(0o600)).unwrap();
    clean(&err(read(&junk)));
    let open = s.0.join(format!("open-{NASTY}"));
    std::fs::write(&open, b"x").unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o666)).unwrap();
    clean(&err(read(&open)));
    let link = s.0.join(format!("link-{NASTY}"));
    std::os::unix::fs::symlink(&empty, &link).unwrap();
    clean(&err(read(&link)));
}

#[cfg(feature = "remote-listeners")]
#[test]
fn tls_crl_content_errors_are_escaped() {
    use rustls::pki_types::CertificateRevocationListDer;
    let garbage = [CertificateRevocationListDer::from(vec![0u8, 1, 2])];
    clean(&err(crate::tls_crl::check_one_per_issuer(
        &garbage,
        &nasty_gone(),
    )));
    clean(&err(crate::tls_crl::check_cas_and_times(
        &garbage,
        &[],
        None,
        1_000,
        &nasty_gone(),
    )));
}

#[cfg(feature = "remote-listeners")]
#[test]
fn tls_crl_log_lines_are_escaped() {
    clean(&crate::tls_crl::expired_file_alert(&nasty_gone()));
    clean(&crate::tls_crl::start_line(&nasty_gone()));
    clean(&crate::tls_crl::notice_line_at(
        "ALERT",
        &nasty_gone(),
        1,
        1,
        crate::tls_crl::Notice::Expired,
    ));
}

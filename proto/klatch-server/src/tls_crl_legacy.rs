//! A frozen, test-only copy of `read_crls_as`, `check_cas_and_times` and `notice_line_at` as they were before the health
//! refactor of `tls_crl.rs` (#1441), for the differential tests in `tls_crl_diff_tests.rs`. Do not tidy it: its value is
//! that it does not change. The only difference from the original is that the lines the original printed with `eprintln!`
//! are collected and returned, so the tests can compare them.

use super::*;

pub(super) type Crls = Result<(Vec<CertificateRevocationListDer<'static>>, Option<i64>)>;

pub(super) fn read_crls_as(
    path: &Path,
    ca_subjects: &[&[u8]],
    intermediates: Option<&[&[u8]]>,
    now: i64,
    stage: Stage,
    euid: u32,
) -> (Crls, Vec<String>) {
    let mut lines = Vec::new();
    let r = read_inner(
        path,
        ca_subjects,
        intermediates,
        now,
        stage,
        euid,
        &mut lines,
    );
    (r, lines)
}

fn read_inner(
    path: &Path,
    ca_subjects: &[&[u8]],
    intermediates: Option<&[&[u8]]>,
    now: i64,
    stage: Stage,
    euid: u32,
    lines: &mut Vec<String>,
) -> Crls {
    let shown = shown_path(path);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP) => {
                anyhow::anyhow!(
                    "the client CRL file {shown} is a symbolic link: name the file itself"
                )
            }
            _ => anyhow::anyhow!("cannot open the client CRL file {shown}: {}", e.kind()),
        })?;
    let meta = file
        .metadata()
        .map_err(|e| anyhow::anyhow!("cannot inspect the client CRL file {shown}: {}", e.kind()))?;
    if !meta.is_file() {
        bail!("the client CRL file {shown} is not a regular file");
    }
    if !owner_ok(meta.uid(), euid) {
        bail!("the client CRL file {shown} is not owned by the user running the server or by root");
    }
    if meta.len() > MAX_BYTES {
        bail!("the client CRL file {shown} is larger than 4 MiB: it is not read");
    }
    let mode = meta.mode() & 0o777;
    if mode & 0o022 != 0 {
        bail!(
            "the client CRL file {shown} is writable by group or other (mode {mode:04o}): whoever can write it can un-revoke a certificate; use 0644 or stricter"
        );
    }
    let mut bytes = Vec::new();
    (&file)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| anyhow::anyhow!("cannot read the client CRL file {shown}: {}", e.kind()))?;
    if bytes.len() as u64 > MAX_BYTES {
        bail!(
            "the client CRL file {shown} grew beyond 4 MiB while it was being read: it is refused"
        );
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        bail!("the client CRL file {shown} is empty");
    }
    let mut crls: Vec<CertificateRevocationListDer<'static>> = Vec::new();
    for crl in CertificateRevocationListDer::pem_slice_iter(&bytes) {
        let crl =
            crl.map_err(|_| anyhow::anyhow!("the client CRL file {shown} is not valid PEM"))?;
        if crls.len() == MAX_CRLS {
            bail!(
                "the client CRL file {shown} holds more than {MAX_CRLS} CRLs: at most {MAX_CRLS} are accepted"
            );
        }
        crls.push(crl);
    }
    if crls.is_empty() {
        bail!("the client CRL file {shown} holds no CRL (a PEM block X509 CRL)");
    }
    check_one_per_issuer(&crls, path)?;
    let notices = check_cas_and_times(&crls, ca_subjects, intermediates, now, path)?;
    let reload = matches!(stage, Stage::Reload { .. });
    let earliest = crls
        .iter()
        .filter_map(|c| next_update_of(c.as_ref()).ok())
        .min();
    if let Stage::Reload { in_force_due } = stage
        && earliest.is_some_and(|at| at <= now)
        && in_force_due.is_some_and(|due| due > now)
    {
        lines.push(expired_file_alert(path));
        bail!(
            "the client CRL file {shown} has passed its nextUpdate while the CRL in force has not: it is refused and the CRL in force stays (an expired list is older than the one in force and would refuse every client certificate of its issuer)"
        );
    }
    for (n, notice) in &notices {
        let level = if reload && *notice == Notice::Expired {
            "ALERT"
        } else {
            "warning"
        };
        lines.push(notice_line_at(level, path, *n, crls.len(), *notice));
    }
    Ok((crls, earliest))
}

pub(super) fn check_cas_and_times(
    crls: &[CertificateRevocationListDer<'_>],
    ca_subjects: &[&[u8]],
    intermediates: Option<&[&[u8]]>,
    now: i64,
    path: &Path,
) -> Result<Vec<(usize, Notice)>> {
    let shown = shown_path(path);
    let mut notices = Vec::new();
    for (i, crl) in crls.iter().enumerate() {
        let n = i + 1;
        let Some(issuer) = issuer_of(crl.as_ref()) else {
            bail!(
                "the client CRL file {shown} holds a CRL whose issuer cannot be read: it is not a valid X.509 CRL"
            );
        };
        let at = match next_update_of(crl.as_ref()) {
            Ok(at) => at,
            Err(TimeError::MissingNextUpdate) => bail!(
                "the client CRL file {shown} holds a CRL (number {n}) that has no nextUpdate: it is not a valid CRL for this server (the verifier refuses a CRL without one); ask the CA for a CRL with a nextUpdate"
            ),
            Err(TimeError::BeforeEpoch) => bail!(
                "the client CRL file {shown} holds a CRL (number {n}) with a thisUpdate or nextUpdate before 1970, which the verifier does not accept: it is not a valid CRL for this server"
            ),
            Err(TimeError::Unreadable) => bail!(
                "the client CRL file {shown} holds a CRL (number {n}) whose thisUpdate or nextUpdate is not a valid time: it is not a valid X.509 CRL"
            ),
        };
        if !ca_subjects.contains(&issuer) {
            match intermediates {
                Some(listed) if !listed.contains(&issuer) => bail!(
                    "the client CRL file {shown} holds a CRL (number {n}) whose issuer matches no CA in the client CA file and no certificate in the client intermediates file: it would do nothing; list its issuer certificate in the client intermediates file, or remove the CRL"
                ),
                Some(_) => {}
                None => notices.push((n, Notice::NoCa)),
            }
        }
        if at <= now {
            notices.push((n, Notice::Expired));
        } else if at - now <= SOON_SECS {
            notices.push((n, Notice::ExpiresSoon));
        }
    }
    Ok(notices)
}

pub(super) fn notice_line_at(
    level: &str,
    path: &Path,
    n: usize,
    of: usize,
    notice: Notice,
) -> String {
    let what = match notice {
        Notice::Expired => {
            "has passed its nextUpdate, so every client certificate of its issuer is refused (expiry is enforced): replace the CRL file and send SIGHUP to reload it (or restart the server)"
        }
        Notice::ExpiresSoon => {
            "passes its nextUpdate within 7 days, after which every client certificate of its issuer is refused (expiry is enforced): replace the CRL file and send SIGHUP to reload it (or restart the server) before then"
        }
        Notice::NoCa => {
            "matches no CA in the client CA file; it only applies to clients that present an intermediate CA with that name; if that is not intended it does nothing"
        }
    };
    format!(
        "klatch-server: https: client certificate revocation: {level}: CRL {n} of {of} {what} (client CRL file {})",
        shown_path(path)
    )
}

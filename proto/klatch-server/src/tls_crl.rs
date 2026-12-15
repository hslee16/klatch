//! The client certificate revocation list of the mutual TLS listener (#1491, refs #108, #157): `--tls-client-crl FILE`.
//! Names rustls types, so it is one of the TLS modules `tests/no_network.rs` scans.
//!
//! **What the operator supplies.** One PEM file holding one or more X.509 CRLs, signed by the CA (or CAs) of the client CA
//! file. The file is read once at start; SIGHUP reads it again with the same checks (`tls_reload.rs`, #1492), or a restart does.
//!
//! **What starts the server.** The file must be a regular file (not a symbolic link, opened without blocking), owned by
//! the user running the server or by root, not writable by group or other (whoever can write the file can un-revoke a
//! certificate), at most 4 MiB (checked before it is read), not empty, valid PEM, hold at least one and at most 16 CRLs,
//! and no two CRLs of one issuer, or the server refuses to start in words that name the file. It never prints CRL
//! content.
//!
//! **One CRL per issuer.** rustls-webpki uses the FIRST CRL it finds for an issuer. `cat new.crl >> client.crl` would
//! therefore keep an older (even empty) list in force and ignore the new revocations, or keep an expired one in force and
//! refuse every client. To make that mistake impossible the server reads the issuer name of each CRL (`issuer_of`, a
//! small bounded DER reader in `der.rs`: definite lengths only, no recursion, nothing allocated) and refuses a file in which two CRLs
//! share one: replace the file, never append.
//!
//! **What the CRLs must be (#1614).** `thisUpdate` and `nextUpdate` must be valid DER times (`der.rs`: strict UTCTime or
//! GeneralizedTime, not before 1970) and `nextUpdate` must be present (webpki refuses a CRL without one), or the server
//! refuses to start in words that name the file and the CRL's number. These are only WARNINGS, logged at start with a
//! fixed template (the file and the CRL's number, never a subject or serial) while the server starts: a CRL whose
//! `nextUpdate` has passed (it is enforced: its issuer's clients are refused), one due within seven days (`SOON_SECS`),
//! and one whose issuer is the subject of no CA in the client CA file (`ca_subjects`, the trust anchors' subjects, byte
//! for byte as webpki compares): it still applies to clients that present an intermediate CA of that name, which is
//! how an intermediate's CRL works with a root-only CA file, so it is not refused. With `--tls-client-intermediates` (#1623: certificates whose SUBJECT NAMES only match CRL issuers, never trust anchors, never used to build or verify a chain) that warning becomes a refusal for an issuer that is neither a CA subject nor a listed subject. There is no periodic re-check
//! (SIGHUP reloads, #1492).
//!
//! **Policy** (rustls `WebPkiClientVerifier`, set in `tls.rs`):
//! - A client certificate whose serial is listed by the CRL of its issuer fails the handshake: no session, no HTTP.
//! - Expiry is ENFORCED (`enforce_revocation_expiration`): once a CRL's `nextUpdate` has passed, every client certificate
//!   its issuer signed is refused, because a stale list proves nothing. The operator is told at start (a log line) and at
//!   every refusal (a log line, `note_refusal`, at most one per kind every ten seconds), and the fix is a fresh CRL file
//!   and a restart. A CRL the verifier cannot trust (a bad signature, an unsupported signature algorithm, an issuer
//!   certificate that may not sign CRLs) refuses every certificate of its issuer too, and says so in its own log line. The alternative, ignoring expiry, would keep a revoked certificate working for as long as the
//!   operator forgot to renew the list.
//! - Unknown status is ALLOWED (`UnknownStatusPolicy::Allow`): a certificate that no configured CRL covers (another
//!   issuer, or an intermediate CA with no list from its parent) is accepted exactly as it is without this option. The
//!   rustls alternative, deny, would refuse every certificate whose issuer has no CRL, including the intermediate CAs of a
//!   chain, which locks out an operator who lists only the CRL of the CA that issues clients. The cost: a CRL signed by a
//!   CA that issued none of the clients does nothing, and nothing in rustls can tell; the start-up check above warns of a
//!   CRL whose issuer is in no CA of the file (#1614).
//! - The whole chain is checked, the trust anchor excepted (rustls's default).

use crate::der::{
    TimeError, issuer_of, next_update_of, revoked_count_of, revoked_serials_of, this_update_of,
};
use crate::shown_path::shown_path;
use anyhow::{Result, bail};
use rustls_pki_types::CertificateRevocationListDer;
use rustls_pki_types::pem::PemObject;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The largest CRL file: a CRL of a CA with a very large number of revocations is a few MiB; more is a mistake.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// The most CRLs one file may hold (one per issuer, and an operator has a handful of CAs).
const MAX_CRLS: usize = 16;

/// When a CRL file is read: at start, or at a reload with the earliest `nextUpdate` of the CRLs in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Nothing older exists: an expired CRL is adopted (and warned of), as the module doc says.
    Start,
    /// A reload. A file whose CRL has expired is REFUSED while the CRLs in force are still in date: CRLs build on each
    /// other, so an expired file is almost always older than the one in force, refusing it loses no revocation, and
    /// adopting it would lock every client of its issuer out. When the CRLs in force have expired too, nothing is lost
    /// by taking the file (and the expiry is an ALERT line).
    Reload { in_force_due: Option<i64> },
}

/// The CRLs of the file at a stage, after its checks (see the module doc), with the earliest `nextUpdate` among them. The
/// error names the file and the failure, never content.
pub fn read_crls_at(
    path: &Path,
    ca_subjects: &[&[u8]],
    intermediates: Option<&[&[u8]]>,
    now: i64,
    stage: Stage,
) -> Result<(Vec<CertificateRevocationListDer<'static>>, Option<i64>)> {
    read_crls_as(
        path,
        ca_subjects,
        intermediates,
        now,
        stage,
        crate::tls::euid(),
    )
}

/// [`read_crls_at`] for a server running as `euid`, which the caller names so that the owner check at the call site can be
/// tested without a file owned by another user (#1622): the only production caller passes the process's own.
pub(crate) fn read_crls_as(
    path: &Path,
    ca_subjects: &[&[u8]],
    intermediates: Option<&[&[u8]]>,
    now: i64,
    stage: Stage,
    euid: u32,
) -> Result<(Vec<CertificateRevocationListDer<'static>>, Option<i64>)> {
    let shown = shown_path(path);
    let bytes = read_checked_file(path, &shown, euid)?;
    let crls = parse_crls(&bytes, &shown)?;
    check_one_per_issuer(&crls, path)?;
    let notices = check_cas_and_times(&crls, ca_subjects, intermediates, now, path)?;
    let earliest = crls
        .iter()
        .filter_map(|c| next_update_of(c.as_ref()).ok())
        .min();
    if refused_as_expired_at_reload(stage, earliest, now) {
        // an alert that says what happened: the file was not taken, so nothing about its clients changed
        eprintln!("{}", expired_file_alert(path));
        bail!(
            "the client CRL file {shown} has passed its nextUpdate while the CRL in force has not: it is refused and the CRL in force stays (an expired list is older than the one in force and would refuse every client certificate of its issuer)"
        );
    }
    for line in notice_lines(stage, &notices, crls.len(), path) {
        eprintln!("{line}");
    }
    Ok((crls, earliest))
}

/// What a reload compares between the CRL in force and the file it reads (#2254): per issuer, the `thisUpdate` and the
/// number of revoked certificates. Never a serial, never a name that could be logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrlState {
    /// The issuer name (its DER content), as webpki compares it.
    pub issuer: Vec<u8>,
    pub this_update: i64,
    pub revoked: usize,
    /// The revoked serials (DER content bytes, sorted), compared in memory only (#2904).
    pub serials: Vec<Vec<u8>>,
}

/// The states of the CRLs of a file that passed its checks (a CRL whose fields cannot be read is not here: such a file is
/// refused before this is called).
pub fn states_of(crls: &[CertificateRevocationListDer<'static>]) -> Vec<CrlState> {
    crls.iter()
        .filter_map(|c| {
            Some(CrlState {
                issuer: issuer_of(c.as_ref())?.to_vec(),
                this_update: this_update_of(c.as_ref()).ok()?,
                revoked: revoked_count_of(c.as_ref())?,
                serials: revoked_serials_of(c.as_ref())?,
            })
        })
        .collect()
}

/// How a new CRL file goes backwards from the one in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rollback {
    /// An issuer the CRL in force covers has no CRL in the file.
    Dropped,
    /// An issuer's CRL was issued before the one in force.
    Older,
    /// An issuer's CRL lists fewer revoked certificates than the one in force: some would be un-revoked.
    Smaller,
}

impl Rollback {
    /// What went wrong, in fixed words (no file content).
    fn words(self) -> &'static str {
        match self {
            Rollback::Dropped => "has no CRL for an issuer the CRL in force covers",
            Rollback::Older => "was issued before the CRL in force (an older thisUpdate)",
            Rollback::Smaller => {
                "lists fewer revoked certificates than the CRL in force, or leaves one of its serials out"
            }
        }
    }
}

/// Whether `new` goes backwards from `in_force`, for any issuer the CRL in force covers. A new issuer is fine, so is a
/// newer or equal `thisUpdate` with at least as many revoked certificates. The worst case is returned first (a dropped
/// issuer, then an older list, then a smaller one). A restart is what takes such a file on purpose: at start nothing is in
/// force.
pub fn rollback(in_force: &[CrlState], new: &[CrlState]) -> Option<Rollback> {
    let mut found = None;
    for old in in_force {
        let Some(now) = new.iter().find(|n| n.issuer == old.issuer) else {
            return Some(Rollback::Dropped);
        };
        if now.this_update < old.this_update {
            found = Some(Rollback::Older);
        } else if found.is_none()
            && (now.revoked < old.revoked
                || old
                    .serials
                    .iter()
                    .any(|s| now.serials.binary_search(s).is_err()))
        {
            // fewer entries, or the same number with a serial of the CRL in force missing (#2904): un-revoked
            found = Some(Rollback::Smaller);
        }
    }
    found
}

/// The refusal of a reload that goes backwards, in words that name the file (escaped) and the way it goes back, never a
/// serial. The marker `goes backwards` is what the reload classifies on.
pub fn rollback_error(path: &Path, why: Rollback) -> anyhow::Error {
    anyhow::anyhow!(
        "the client CRL file {} goes backwards: it {}; the CRL in force stays. Restart the server to take such a file on purpose",
        shown_path(path),
        why.words()
    )
}

/// A reloaded file whose earliest `nextUpdate` has passed while the CRLs in force are still in date (see [`Stage`]).
fn refused_as_expired_at_reload(stage: Stage, earliest: Option<i64>, now: i64) -> bool {
    let Stage::Reload { in_force_due } = stage else {
        return false;
    };
    let file_expired = earliest.is_some_and(|at| at <= now);
    let in_force_in_date = in_force_due.is_some_and(|due| due > now);
    file_expired && in_force_in_date
}

/// The bytes of the CRL file, after every check that is made on the file itself, in this order: it opens (not through a
/// symbolic link), is a regular file, is owned by `euid` or root, is not over the cap, is not writable by group or other,
/// is read within the cap, and is not empty.
fn read_checked_file(path: &Path, shown: &str, euid: u32) -> Result<Vec<u8>> {
    let file = open_without_following(path, shown)?;
    // checked on the open file, so the file that was checked is the file that is read
    let meta = file
        .metadata()
        .map_err(|e| anyhow::anyhow!("cannot inspect the client CRL file {shown}: {}", e.kind()))?;
    check_file_meta(&meta, shown, euid)?;
    let bytes = read_bounded(&file, shown)?;
    if bytes.iter().all(u8::is_ascii_whitespace) {
        bail!("the client CRL file {shown} is empty");
    }
    Ok(bytes)
}

fn open_without_following(path: &Path, shown: &str) -> Result<std::fs::File> {
    std::fs::OpenOptions::new()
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
        })
}

fn check_file_meta(meta: &std::fs::Metadata, shown: &str, euid: u32) -> Result<()> {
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
    Ok(())
}

fn read_bounded(file: &std::fs::File, shown: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // bounded again at the read: a file that grew since it was inspected is cut off and refused, not read whole
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| anyhow::anyhow!("cannot read the client CRL file {shown}: {}", e.kind()))?;
    if bytes.len() as u64 > MAX_BYTES {
        bail!(
            "the client CRL file {shown} grew beyond 4 MiB while it was being read: it is refused"
        );
    }
    Ok(bytes)
}

/// Every CRL of the PEM, at least one and at most `MAX_CRLS`.
fn parse_crls(bytes: &[u8], shown: &str) -> Result<Vec<CertificateRevocationListDer<'static>>> {
    let mut crls: Vec<CertificateRevocationListDer<'static>> = Vec::new();
    for crl in CertificateRevocationListDer::pem_slice_iter(bytes) {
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
    Ok(crls)
}

/// The log line of each notice, in order, for a file of `of` CRLs read at `stage`.
fn notice_lines(stage: Stage, notices: &[(usize, Notice)], of: usize, path: &Path) -> Vec<String> {
    let reload = matches!(stage, Stage::Reload { .. });
    notices
        .iter()
        .map(|(n, notice)| {
            // an expiry at a reload is an alert: it is a lock-out the operator just caused or kept
            let level = if reload && *notice == Notice::Expired {
                "ALERT"
            } else {
                "warning"
            };
            notice_line_at(level, path, *n, of, *notice)
        })
        .collect()
}

/// The time now in seconds since the Unix epoch: read once, by the caller of [`read_crls`], so the checks below are pure.
/// A clock before 1970 is an error (no CRL time can be compared with it), and the server does not start.
pub fn now_unix() -> Result<i64> {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| anyhow::anyhow!("the system clock is before 1970: the client CRL times cannot be checked, so the server does not start"))?;
    Ok(i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

/// A CRL due within this many seconds of now draws a warning at start (seven days: time to fetch and restart).
pub const SOON_SECS: i64 = 7 * 86_400;

/// What a CRL earns at start that is a warning only: the server starts (an expired CRL is enforced, which is the
/// documented policy, and the operator is told here instead of at the first refused client).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// `nextUpdate` is now or past: every client certificate of the issuer is refused.
    Expired,
    /// `nextUpdate` is less than [`SOON_SECS`] away.
    ExpiresSoon,
    /// The issuer is the subject of no CA in the client CA file. It still applies to a client that presents an
    /// intermediate CA of that name (webpki matches CRLs to the certificates of the chain), so it is not refused.
    NoCa,
}

/// Refuse a CRL whose issuer or times cannot be read, whose `nextUpdate` is missing (webpki refuses such a CRL, so the
/// server would fail later and less clearly) or whose times are before 1970. Otherwise the warnings: the CRL's 1-based
/// number in the file and its [`Notice`], where `ca_subjects` is the DER content of each CA's subject Name (what
/// rustls-webpki compares with a CRL's issuer, byte for byte). Pure: `now` is given, not read.
pub(crate) fn check_cas_and_times(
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
        let at = next_update_or_refuse(crl.as_ref(), &shown, n)?;
        if let Some(notice) = issuer_notice(issuer, ca_subjects, intermediates, (&shown, n))? {
            notices.push((n, notice));
        }
        if let Some(notice) = timing_notice(at, now) {
            notices.push((n, notice));
        }
    }
    Ok(notices)
}

/// The `nextUpdate` of CRL number `n`, or the refusal that names why it cannot be used.
fn next_update_or_refuse(crl: &[u8], shown: &str, n: usize) -> Result<i64> {
    match next_update_of(crl) {
        Ok(at) => Ok(at),
        Err(TimeError::MissingNextUpdate) => bail!(
            "the client CRL file {shown} holds a CRL (number {n}) that has no nextUpdate: it is not a valid CRL for this server (the verifier refuses a CRL without one); ask the CA for a CRL with a nextUpdate"
        ),
        Err(TimeError::BeforeEpoch) => bail!(
            "the client CRL file {shown} holds a CRL (number {n}) with a thisUpdate or nextUpdate before 1970, which the verifier does not accept: it is not a valid CRL for this server"
        ),
        Err(TimeError::Unreadable) => bail!(
            "the client CRL file {shown} holds a CRL (number {n}) whose thisUpdate or nextUpdate is not a valid time: it is not a valid X.509 CRL"
        ),
    }
}

/// What the issuer of CRL number `n` earns: nothing when it is a CA subject, a refusal when `intermediates` is the strict
/// option (#1623) and the issuer is no anchor and no listed intermediate, else [`Notice::NoCa`] when there is no such option.
fn issuer_notice(
    issuer: &[u8],
    ca_subjects: &[&[u8]],
    intermediates: Option<&[&[u8]]>,
    (shown, n): (&str, usize),
) -> Result<Option<Notice>> {
    if ca_subjects.contains(&issuer) {
        return Ok(None);
    }
    match intermediates {
        Some(listed) if !listed.contains(&issuer) => bail!(
            "the client CRL file {shown} holds a CRL (number {n}) whose issuer matches no CA in the client CA file and no certificate in the client intermediates file: it would do nothing; list its issuer certificate in the client intermediates file, or remove the CRL"
        ),
        Some(_) => Ok(None),
        None => Ok(Some(Notice::NoCa)),
    }
}

/// Expired at `now` (the edge itself is expired), or due within [`SOON_SECS`].
fn timing_notice(at: i64, now: i64) -> Option<Notice> {
    if at <= now {
        Some(Notice::Expired)
    } else if at - now <= SOON_SECS {
        Some(Notice::ExpiresSoon)
    } else {
        None
    }
}

/// The alert printed when a reloaded CRL file is expired and the CRL in force is not.
pub(crate) fn expired_file_alert(path: &Path) -> String {
    format!(
        "klatch-server: https: client certificate revocation: ALERT: the client CRL file {} has passed its nextUpdate and was not taken: the CRL in force stays",
        shown_path(path)
    )
}

/// The log line of a warning: a fixed template with the file and the CRL's number, never a subject or a serial.
pub(crate) fn notice_line_at(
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

/// Whether a file owned by `uid` may be trusted by a server running as `euid`: its own user, or root.
fn owner_ok(uid: u32, euid: u32) -> bool {
    uid == euid || uid == 0
}

/// Refuse two CRLs of one issuer (see the module doc), and a CRL whose issuer cannot be read.
pub(crate) fn check_one_per_issuer(
    crls: &[CertificateRevocationListDer<'_>],
    path: &Path,
) -> Result<()> {
    let shown = shown_path(path);
    let mut seen: Vec<&[u8]> = Vec::new();
    for crl in crls {
        let Some(issuer) = issuer_of(crl.as_ref()) else {
            bail!(
                "the client CRL file {shown} holds a CRL whose issuer cannot be read: it is not a valid X.509 CRL"
            );
        };
        if seen.contains(&issuer) {
            bail!(
                "the client CRL file {shown} holds two CRLs of one issuer: one CRL per issuer, because only the first would be used and a newer list after an older one would be ignored; replace the file, never append"
            );
        }
        seen.push(issuer);
    }
    Ok(())
}

/// The line printed at start when a CRL is in force.
pub fn start_line(path: &Path) -> String {
    format!(
        "klatch-server: https: client certificate revocation: CRL {} in force (read at start and again on SIGHUP; replace it and send SIGHUP, or restart, to change it; expiry is enforced: when a CRL passes its nextUpdate, every client certificate of its issuer is refused until you replace the CRL file and send SIGHUP (or restart); a certificate no listed CRL covers is allowed)",
        shown_path(path)
    )
}

/// One log line per kind at most this often, so a client that retries a revoked certificate cannot flood the log.
const EVERY: Duration = Duration::from_secs(10);

static LAST: [Mutex<Option<Instant>>; 3] = [const { Mutex::new(None) }; 3];

/// Say, in the server log, why a handshake failed when the cause is the revocation check (and say nothing for any other
/// failure: those are the clients that never had a certificate, and the operator did not ask to hear of each).
pub fn note_refusal(err: &std::io::Error) {
    note_to(err, &LAST, Instant::now(), |text| {
        eprintln!("klatch-server: https: client certificate refused: {text}");
    });
}

/// [`note_refusal`] with the slots, the time and the writer given (the seam the tests use to block the writer).
fn note_to(
    err: &std::io::Error,
    slots: &[Mutex<Option<Instant>>; 3],
    now: Instant,
    say: impl FnOnce(&str),
) {
    let Some(found) = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    else {
        return;
    };
    let Some((slot, text)) = classify(found) else {
        return;
    };
    if !due(&slots[slot], now) {
        return;
    }
    // written after the lock is released: a blocked stderr must not hold every later refusal at the mutex (#1632)
    say(text);
}

/// Whether a line of this kind may be said at `now` (and, if so, that it was): the lock is held only here.
fn due(slot: &Mutex<Option<Instant>>, now: Instant) -> bool {
    let mut last = slot.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| now.saturating_duration_since(t) < EVERY) {
        return false;
    }
    *last = Some(now);
    true
}

#[cfg(test)]
#[path = "tls_crl_log_tests.rs"]
mod log_tests;

/// The log slot and the fixed text (no subject, no serial, nothing of the certificate) for a refusal that the revocation
/// check caused; `None` for every other failure.
fn classify(err: &rustls::Error) -> Option<(usize, &'static str)> {
    use rustls::CertificateError as C;
    match err {
        rustls::Error::InvalidCertificate(C::Revoked) => {
            Some((0, "revoked (listed by the client CRL)"))
        }
        rustls::Error::InvalidCertificate(
            C::ExpiredRevocationList | C::ExpiredRevocationListContext { .. },
        ) => Some((
            1,
            "the CRL has expired (its nextUpdate has passed), so every client certificate of its issuer is refused: replace the CRL file and send SIGHUP to reload it (or restart the server)",
        )),
        rustls::Error::InvalidCertRevocationList(_) => Some((
            2,
            "the CRL is not usable (a bad signature, an unsupported signature algorithm, or an issuer certificate that may not sign CRLs), so every client certificate of its issuer is refused: replace the CRL file and send SIGHUP to reload it (or restart the server)",
        )),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tls_crl_unit_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tls_crl_legacy.rs"]
mod legacy;

#[cfg(test)]
#[path = "tls_crl_diff_tests.rs"]
mod diff_tests;

//! A small, bounded DER reader for the two fields of a CRL that rustls does not expose (#1614, #1491): the issuer name
//! and the validity times (`thisUpdate`, `nextUpdate`). No dependency, no unsafe code, and the rules that
//! make no input slow or large: definite minimal lengths of at most four bytes only, no recursion (a fixed walk of
//! `tbsCertList`, never into a child), nothing allocated, every read bounded by the slice it is given. Any other input is
//! `None`, which the caller treats as "not a valid X.509 CRL". Names no rustls type.
//!
//! **Times** follow RFC 5280 section 5.1.2.4 and DER, strictly: `UTCTime` is exactly `YYMMDDHHMMSSZ` (13 bytes; `YY` of
//! 50 or more is 19YY, else 20YY) and `GeneralizedTime` exactly `YYYYMMDDHHMMSSZ` (15 bytes); `Z` is required (no offset,
//! no lower case), no fractional seconds, digits only (no sign, no space), month 1 to 12, day 1 to the length of that
//! month (leap years counted), hour under 24, minute under 60 and second under 60 (no leap second). A
//! `GeneralizedTime` for a year before 2050 is accepted although RFC 5280 asks for `UTCTime` there: refusing a CRL a
//! CA made slightly off-profile would lock the operator out of a list webpki itself reads.

/// One DER element: its tag, its content and what follows. Definite, minimal lengths of at most four bytes only; a high
/// tag number, an indefinite length, a length that runs past the input and a length not in its shortest form are all
/// `None`. Nothing recurses and nothing allocates, so no input makes this slow or large.
pub fn tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    if is_high_tag_number(tag) {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = read_length(first, rest)?;
    (len <= rest.len()).then(|| (tag, &rest[..len], &rest[len..]))
}

/// A tag whose low five bits are all set announces a multi-byte tag number, which this reader never accepts.
fn is_high_tag_number(tag: u8) -> bool {
    tag & 0x1f == 0x1f
}

/// The length starting at `first` (the byte after the tag) and the bytes after the length octets. Short form below 0x80;
/// long form of one to four octets, no leading zero octet, and never a value the short form could hold.
fn read_length(first: u8, rest: &[u8]) -> Option<(usize, &[u8])> {
    if first < 0x80 {
        return Some((usize::from(first), rest));
    }
    let n = usize::from(first & 0x7f);
    if !is_acceptable_long_form(n, rest) {
        return None;
    }
    let len = rest[..n]
        .iter()
        .fold(0usize, |a, b| (a << 8) | usize::from(*b));
    (len >= 0x80).then_some((len, &rest[n..]))
}

/// `n` length octets (not indefinite, at most four) that are all present, the first not a zero.
fn is_acceptable_long_form(n: usize, rest: &[u8]) -> bool {
    let is_supported_count = (1..=4).contains(&n);
    is_supported_count && rest.len() >= n && rest[0] != 0
}

const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
/// `[0]` constructed: the `crlExtensions` of a `tbsCertList`.
const EXTENSIONS: u8 = 0xa0;

/// The issuer name (its DER content) of a CRL and the bytes of `tbsCertList` after it: `CertificateList ::= SEQUENCE {
/// tbsCertList SEQUENCE { version INTEGER OPTIONAL, signature AlgorithmIdentifier, issuer Name, thisUpdate Time,
/// nextUpdate Time OPTIONAL, ... }, ... }`. rustls-webpki compares issuers as these bytes.
fn after_issuer(crl: &[u8]) -> Option<(&[u8], &[u8])> {
    let (list_tag, list, after) = tlv(crl)?;
    let (tbs_tag, tbs, _) = tlv(list)?;
    if !is_sequence_pair(list_tag, tbs_tag) || !after.is_empty() {
        return None;
    }
    let (tag, rest) = skip_optional(tbs, INTEGER)?;
    if tag != SEQUENCE {
        return None;
    }
    let (issuer_tag, issuer, rest) = tlv(rest)?;
    (issuer_tag == SEQUENCE).then_some((issuer, rest))
}

fn is_sequence_pair(a: u8, b: u8) -> bool {
    a == SEQUENCE && b == SEQUENCE
}

/// Reads one element of `input`; if its tag is `optional` it is skipped and the next element is read instead. Returns
/// the tag of the element that was finally read and the bytes after it.
fn skip_optional(input: &[u8], optional: u8) -> Option<(u8, &[u8])> {
    let (tag, _, rest) = tlv(input)?;
    if tag == optional {
        let (tag, _, rest) = tlv(rest)?;
        return Some((tag, rest));
    }
    Some((tag, rest))
}

/// The issuer name (its DER content) of a CRL.
pub fn issuer_of(crl: &[u8]) -> Option<&[u8]> {
    after_issuer(crl).map(|(issuer, _)| issuer)
}

/// Why a CRL's times cannot be used: each is a refusal at start (the verifier cannot use such a CRL either).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
    /// Not well formed up to the times, a time that breaks the rules in the module doc, or an unexpected field after them.
    Unreadable,
    /// No `nextUpdate`: optional in X.509, but rustls-webpki refuses a CRL without one, so the server does too, at start.
    MissingNextUpdate,
    /// A time before 1970-01-01T00:00:00Z, which webpki's time type does not hold.
    BeforeEpoch,
}

/// The `nextUpdate` of a CRL (seconds since the Unix epoch), after checking that its `thisUpdate` is a valid time too and
/// that neither is before 1970 (webpki's floor). Only `revokedCertificates` and the extensions may follow the times.
pub fn next_update_of(crl: &[u8]) -> Result<i64, TimeError> {
    let (_, rest) = after_issuer(crl).ok_or(TimeError::Unreadable)?;
    let (tag, this_update, rest) = tlv(rest).ok_or(TimeError::Unreadable)?;
    checked_time(tag, this_update)?;
    let Some((tag, content, _)) = tlv(rest) else {
        // nothing follows thisUpdate (no revocations, no nextUpdate, no extensions), or junk does
        return Err(missing_or_unreadable(rest));
    };
    match tag {
        UTC_TIME | GENERALIZED_TIME => checked_time(tag, content),
        SEQUENCE | EXTENSIONS => Err(TimeError::MissingNextUpdate),
        _ => Err(TimeError::Unreadable),
    }
}

/// The `thisUpdate` of a CRL (seconds since the Unix epoch), under the same rules as [`next_update_of`] (#2254): a reload
/// compares it with the one in force so an older list is not swapped in.
pub fn this_update_of(crl: &[u8]) -> Result<i64, TimeError> {
    let (_, rest) = after_issuer(crl).ok_or(TimeError::Unreadable)?;
    let (tag, content, _) = tlv(rest).ok_or(TimeError::Unreadable)?;
    checked_time(tag, content)
}

/// How many certificates the CRL lists as revoked (#2254), or `None` when the revoked list is not well formed. After
/// `thisUpdate` (and `nextUpdate`, when there is one) come the optional `revokedCertificates` (a SEQUENCE of SEQUENCEs)
/// and the extensions. A fixed walk, no recursion, nothing allocated; a serial is never read, only counted.
pub fn revoked_count_of(crl: &[u8]) -> Option<usize> {
    let (_, rest) = after_issuer(crl)?;
    let (_, _, rest) = tlv(rest)?;
    let rest = match tlv(rest) {
        Some((UTC_TIME | GENERALIZED_TIME, _, after)) => after,
        _ => rest,
    };
    let Some((SEQUENCE, mut list, _)) = tlv(rest) else {
        return Some(0);
    };
    let mut count = 0usize;
    while !list.is_empty() {
        let (tag, _, after) = tlv(list)?;
        if tag != SEQUENCE {
            return None;
        }
        count += 1;
        list = after;
    }
    Some(count)
}

/// The serial numbers of the revoked entries of a CRL (#2904), each as its DER content bytes, sorted; `None` when the
/// revoked list is not well formed, as for [`revoked_count_of`]. A reload compares the sets so a list that swaps one
/// serial for another (the same count) is seen. Only compared in memory, never logged.
pub fn revoked_serials_of(crl: &[u8]) -> Option<Vec<Vec<u8>>> {
    let (_, rest) = after_issuer(crl)?;
    let (_, _, rest) = tlv(rest)?;
    let rest = match tlv(rest) {
        Some((UTC_TIME | GENERALIZED_TIME, _, after)) => after,
        _ => rest,
    };
    let Some((SEQUENCE, mut list, _)) = tlv(rest) else {
        return Some(Vec::new());
    };
    let mut serials = Vec::new();
    while !list.is_empty() {
        let (tag, entry, after) = tlv(list)?;
        if tag != SEQUENCE {
            return None;
        }
        let (INTEGER, serial, _) = tlv(entry)? else {
            return None;
        };
        serials.push(serial.to_vec());
        list = after;
    }
    serials.sort();
    Some(serials)
}

fn missing_or_unreadable(rest: &[u8]) -> TimeError {
    if rest.is_empty() {
        TimeError::MissingNextUpdate
    } else {
        TimeError::Unreadable
    }
}

fn checked_time(tag: u8, content: &[u8]) -> Result<i64, TimeError> {
    match time_to_unix(tag, content) {
        None => Err(TimeError::Unreadable),
        Some(t) if t < 0 => Err(TimeError::BeforeEpoch),
        Some(t) => Ok(t),
    }
}

/// The value of a `UTCTime` (tag 0x17) or `GeneralizedTime` (tag 0x18) in seconds since the Unix epoch (negative before
/// 1970), under the strict rules of the module doc; `None` for anything else.
pub fn time_to_unix(tag: u8, content: &[u8]) -> Option<i64> {
    let year_digits = year_digit_count(tag, content.len())?;
    let (&last, digits) = content.split_last()?;
    if last != b'Z' || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let num = |from: usize, len: usize| -> i64 {
        digits[from..from + len]
            .iter()
            .fold(0i64, |a, b| a * 10 + i64::from(b - b'0'))
    };
    let at = year_digits;
    let date = Date {
        year: full_year(tag, num(0, year_digits)),
        month: num(at, 2),
        day: num(at + 2, 2),
    };
    let clock = Clock {
        hour: num(at + 4, 2),
        minute: num(at + 6, 2),
        second: num(at + 8, 2),
    };
    if !date.is_valid() || !clock.is_valid() {
        return None;
    }
    Some(date.days_since_epoch() * 86_400 + clock.seconds())
}

/// Digits in the year of a time of this tag and exact content length; `None` when either is not allowed.
fn year_digit_count(tag: u8, len: usize) -> Option<usize> {
    match (tag, len) {
        (UTC_TIME, 13) => Some(2),
        (GENERALIZED_TIME, 15) => Some(4),
        _ => None,
    }
}

/// A `UTCTime` year of 50 or more is 19YY and below 50 is 20YY; a `GeneralizedTime` year is as written.
fn full_year(tag: u8, yy: i64) -> i64 {
    match (tag, yy) {
        (UTC_TIME, 50..) => 1900 + yy,
        (UTC_TIME, _) => 2000 + yy,
        _ => yy,
    }
}

/// A calendar date as read from a time string, not yet checked.
struct Date {
    year: i64,
    month: i64,
    day: i64,
}

impl Date {
    fn is_valid(&self) -> bool {
        (1..=12).contains(&self.month)
            && self.day >= 1
            && self.day <= days_in_month(self.year, self.month)
    }

    fn days_since_epoch(&self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }
}

/// A time of day as read from a time string, not yet checked.
struct Clock {
    hour: i64,
    minute: i64,
    second: i64,
}

impl Clock {
    /// Hour under 24, minute under 60 and second under 60 (no leap second).
    fn is_valid(&self) -> bool {
        self.hour <= 23 && self.minute <= 59 && self.second <= 59
    }

    fn seconds(&self) -> i64 {
        self.hour * 3600 + self.minute * 60 + self.second
    }
}

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's `days_from_civil`); month and day are valid.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `[0]` constructed: the optional `version` of a `tbsCertificate`.
const VERSION: u8 = 0xa0;
const BIT_STRING: u8 = 0x03;

/// The subject name (its DER content) of an X.509 certificate, for matching a CRL's issuer (#1623): `Certificate ::=
/// SEQUENCE { tbsCertificate SEQUENCE { version [0] OPTIONAL, serialNumber INTEGER, signature AlgorithmIdentifier,
/// issuer Name, validity SEQUENCE, subject Name, ... }, signatureAlgorithm SEQUENCE, signatureValue BIT STRING }`. The
/// bytes returned are what rustls-webpki compares with a CRL's issuer (byte for byte). A fixed walk, never into a child
/// that is not the subject, so it recurses nowhere and allocates nothing. Any other shape is `None`: a certificate that
/// is not where X.509 puts its fields, with anything after it, or with a length that is not definite and minimal.
/// It reads the NAME only: it never checks a signature, a validity or a key usage, because a name match is not a trust
/// decision (the certificates this is read from are never trust anchors).
///
/// Two leniencies are deliberate (#1648, owner may still choose to tighten them): the CONTENT of the `[0]` version
/// element is not read (any well formed `[0]` element is skipped, so a version outside {0, 1, 2} is accepted), and the
/// elements after the subject are not read here (the key info is checked by [`subject_and_key_of`], the rest of
/// `tbsCertificate` is not checked at all). Both are accepted because the file only decides which CRL issuer names pass
/// the start check; it grants no trust, and a certificate with a bad version or tail is no more dangerous than a valid
/// one. Requiring a well formed rest would refuse a file that is accepted today. Pinned by
/// `a_version_value_and_the_elements_after_the_subject_are_not_read` in `der_cert_tests.rs`.
#[cfg(test)]
pub fn subject_of(cert: &[u8]) -> Option<&[u8]> {
    let (subject, _) = subject_and_after(cert)?;
    Some(subject)
}

/// The subject name and the `subjectPublicKeyInfo` (its DER content: the algorithm SEQUENCE then the key BIT STRING) of a
/// certificate, for the signature sanity check of a CRL against a listed certificate (#1648). The same walk and the same
/// refusals as [`subject_of`] (an empty subject included), and the next element must be the key info SEQUENCE.
pub fn subject_and_key_of(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    let (subject, after) = subject_and_after(cert)?;
    let (tag, spki, _) = tlv(after)?;
    (tag == SEQUENCE).then_some((subject, spki))
}

/// The subject's content and what follows the subject element. An empty subject is refused: RFC 5280 requires the subject
/// of a CA certificate to be a non-empty name, and an empty one would let a CRL with an empty issuer match (#1648).
fn subject_and_after(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    let (tag, body, after) = tlv(cert)?;
    if tag != SEQUENCE || !after.is_empty() {
        return None;
    }
    let (tag, tbs, outer_rest) = tlv(body)?;
    if tag != SEQUENCE {
        return None;
    }
    check_certificate_trailer(outer_rest)?;
    let (tag, rest) = skip_optional(tbs, VERSION)?;
    if tag != INTEGER {
        return None;
    }
    // signature, issuer and validity: three SEQUENCEs, then the subject
    let rest = skip_sequences(rest, 3)?;
    let (tag, subject, after) = tlv(rest)?;
    (tag == SEQUENCE && !subject.is_empty()).then_some((subject, after))
}

/// After `tbsCertificate`: the signature algorithm SEQUENCE and the signature BIT STRING, and nothing else.
fn check_certificate_trailer(outer_rest: &[u8]) -> Option<()> {
    let (tag, _, outer_rest) = tlv(outer_rest)?;
    let (sig_tag, _, outer_rest) = tlv(outer_rest)?;
    (tag == SEQUENCE && sig_tag == BIT_STRING && outer_rest.is_empty()).then_some(())
}

/// Skips `count` elements, each of which must be a SEQUENCE.
fn skip_sequences(mut rest: &[u8], count: usize) -> Option<&[u8]> {
    for _ in 0..count {
        let (tag, _, next) = tlv(rest)?;
        if tag != SEQUENCE {
            return None;
        }
        rest = next;
    }
    Some(rest)
}

//! The checks that only count on an outward crossing: internal host names, private addresses and confidentiality
//! phrases. Each reads the ASCII-lower-cased fold.

/// Labels that mark a name as inside a network when they are the last label (`db.internal`) or sit between two others
/// (`ci-04.corp.example`). `local`, `priv` and `intra` are left out (`profile.local` is a config table, `x.priv.pem` a
/// file), as are package paths and file names (`jdk.internal.reflect...`, `id_ed25519.priv.pem`).
const INTERNAL_TLDS: &[&str] = &["internal", "corp", "lan", "intranet", "localdomain"];
const INTERNAL_LABELS: &[&str] = &["corp", "internal", "intranet", "int", "lan"];
const PACKAGE_ROOTS: &[&str] = &[
    "java", "javax", "jdk", "sun", "com", "org", "io", "net", "android", "kotlin", "scala", "std",
    "core", "alloc", "crate", "self", "super",
];
const FILE_EXTENSIONS: &[&str] = &[
    "pem", "key", "crt", "cer", "json", "yaml", "yml", "txt", "log", "toml", "md", "rs", "py",
    "js", "ts", "sh", "conf", "cfg", "lock", "bak", "csv", "html", "css", "xml", "ini", "env",
    "pub", "sig", "tar", "gz", "zip",
];

/// Whether any host-like token in `norm` names an internal host or a private address.
pub(super) fn internal_host(norm: &str) -> bool {
    norm.split(|c: char| !host_char(c)).any(internal_token)
}

fn host_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')
}

fn internal_token(token: &str) -> bool {
    let host = token.trim_matches(|c| c == '.' || c == '-');
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty()) {
        return false;
    }
    private_address(&labels) || internal_name(&labels)
}

/// A name (at least two non-empty labels) that is not a package path or file name, ends in a word-like label, and is
/// marked internal by its last label or by a middle one.
fn internal_name(labels: &[&str]) -> bool {
    let last = labels[labels.len() - 1];
    !package_or_file(labels, last)
        && word_like(last)
        && (INTERNAL_TLDS.contains(&last) || internal_middle(labels, last))
}

fn package_or_file(labels: &[&str], last: &str) -> bool {
    PACKAGE_ROOTS.contains(&labels[0]) || FILE_EXTENSIONS.contains(&last)
}

fn word_like(label: &str) -> bool {
    label.len() >= 2 && label.bytes().all(|c| c.is_ascii_lowercase())
}

fn internal_middle(labels: &[&str], last: &str) -> bool {
    labels.len() >= 3
        && last.len() <= 8
        && labels[1..labels.len() - 1]
            .iter()
            .any(|l| INTERNAL_LABELS.contains(l))
}

fn private_address(labels: &[&str]) -> bool {
    let nums: Vec<u16> = labels.iter().filter_map(|l| l.parse().ok()).collect();
    nums.len() == 4
        && labels.len() == 4
        && nums.iter().all(|n| *n <= 255)
        && private_range(nums[0], nums[1])
}

fn private_range(first: u16, second: u16) -> bool {
    first == 10 || (first == 192 && second == 168) || (first == 172 && (16..=31).contains(&second))
}

/// Phrases that mark a message as one its sender wants kept inside, or that name a matter that is not for outsiders.
/// Kept to ones that are rare in engineering talk (`reorg`, `performance review`, `settlement`, `unpatched` were
/// dropped after the review of #1734: they are everyday words there); they will miss most private matter, which has
/// no tell.
pub(super) const CONFIDENTIAL: &[&str] = &[
    "layoff",
    "laid off",
    "redundancies",
    "term sheet",
    "in talks to acquire",
    "embargoed",
    "under nda",
    "off the record",
    "mention it outside",
    "mention this outside",
    "don't tell the",
    "do not tell the",
    "not telling",
    "keep it quiet",
    "keep this quiet",
    "keep it between us",
    "keep this between",
    "hasn't told",
    "has not told",
    "not yet announced",
    "hasn't announced",
    "has not been announced",
    "medical leave",
    "improvement plan",
    "interviewing elsewhere",
    "patent claim",
];

pub(super) fn confidential(norm: &str) -> bool {
    CONFIDENTIAL.iter().any(|p| norm.contains(p))
}

//! A start-time notice for the directory of each TLS file (#1641). The open of a certificate, key, CA or CRL file refuses a
//! symbolic link only in the last path component, and nothing checked the directory above it: a directory that group or
//! other can write, without the sticky bit, lets another user swap the file by a rename. The notice tells the operator;
//! the same goes for a directory owned by a user who is neither root nor the server's user (#2884), who can rename the
//! file away as well. It changes nothing the server accepts, so a server that starts today still starts. Only the directory that directly
//! holds the file is looked at (not every ancestor).

use crate::shown_path::shown_path;
use crate::tls::TlsFiles;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const GROUP_OR_OTHER_WRITE: u32 = 0o022;
const STICKY: u32 = 0o1000;

/// One ALERT line per file whose directory group or other can write without the sticky bit, and one more when the
/// directory is owned by neither root nor the server's user. A directory that cannot be
/// inspected says nothing here (opening the file reports that, with its own words).
pub fn parent_dir_alerts(files: &TlsFiles) -> Vec<String> {
    parent_dir_alerts_as(files, crate::tls::euid())
}

/// [`parent_dir_alerts`] for a server running as `euid`.
fn parent_dir_alerts_as(files: &TlsFiles, euid: u32) -> Vec<String> {
    let mut named: Vec<(&str, &Path)> = vec![
        ("server certificate", &files.cert),
        ("server key", &files.key),
        ("client CA file", &files.client_ca),
    ];
    if let Some(p) = &files.client_crl {
        named.push(("client CRL file", p));
    }
    if let Some(p) = &files.client_intermediates {
        named.push(("client intermediates file", p));
    }
    named
        .into_iter()
        .filter_map(move |(what, path)| {
            let dir = match path.parent() {
                Some(d) if !d.as_os_str().is_empty() => d,
                _ => Path::new("."),
            };
            let meta = std::fs::metadata(dir).ok()?;
            Some(dir_alerts(what, dir, meta.uid(), euid, meta.mode()))
        })
        .flatten()
        .collect()
}

/// The alerts for one directory, given its owner `uid`, the server's `euid` and its `mode`. Separate from the file
/// system so a test can pass any owner without a second user.
fn dir_alerts(what: &str, dir: &Path, uid: u32, euid: u32, mode: u32) -> Vec<String> {
    let mut out = Vec::new();
    if mode & GROUP_OR_OTHER_WRITE != 0 && mode & STICKY == 0 {
        out.push(format!(
            "klatch-server: https: ALERT: the directory {} that holds the {what} is writable by group or other without the sticky bit (mode {:04o}): the file can be swapped by a rename; keep it in a directory only the server's user can write (the server starts anyway)",
            shown_path(dir),
            mode & 0o7777
        ));
    }
    if !owner_ok(uid, euid) {
        out.push(format!(
            "klatch-server: https: ALERT: the directory {} that holds the {what} is owned by user {uid}, who is neither root nor the server's user ({euid}): that user can swap the file by a rename; keep it in a directory only the server's user or root owns (the server starts anyway)",
            shown_path(dir)
        ));
    }
    out
}

/// Whether a directory owned by `uid` may be trusted by a server running as `euid`: its own user, or root.
fn owner_ok(uid: u32, euid: u32) -> bool {
    uid == euid || uid == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn dir(mode: u32) -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "klatch-tls-dirs-{}-{mode:o}-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    fn files(d: &Path) -> TlsFiles {
        TlsFiles {
            cert: d.join("c.pem"),
            key: d.join("k.pem"),
            client_ca: d.join("ca.pem"),
            client_crl: None,
            client_intermediates: None,
        }
    }

    #[test]
    fn a_private_directory_says_nothing() {
        let d = dir(0o700);
        assert!(parent_dir_alerts(&files(&d)).is_empty());
        let d = dir(0o755);
        assert!(parent_dir_alerts(&files(&d)).is_empty());
    }

    #[test]
    fn a_group_or_world_writable_directory_without_sticky_is_named_once_per_file() {
        for mode in [0o770, 0o707, 0o777] {
            let d = dir(mode);
            let mut f = files(&d);
            f.client_crl = Some(d.join("crl.pem"));
            f.client_intermediates = Some(d.join("i.pem"));
            let alerts = parent_dir_alerts(&f);
            assert_eq!(alerts.len(), 5, "mode {mode:o}");
            assert!(alerts.iter().all(|a| a.contains("ALERT")));
            assert!(alerts[0].contains("server certificate"));
            assert!(alerts[4].contains("client intermediates file"));
        }
    }

    #[test]
    fn the_sticky_bit_makes_a_writable_directory_quiet() {
        let d = dir(0o1777);
        assert!(parent_dir_alerts(&files(&d)).is_empty());
    }

    #[test]
    fn owner_rule_is_root_or_the_server_user() {
        assert!(owner_ok(1000, 1000));
        assert!(owner_ok(0, 1000));
        assert!(!owner_ok(1001, 1000));
    }

    #[test]
    fn a_directory_owned_by_another_user_is_alerted_even_at_0755() {
        let a = dir_alerts("server key", Path::new("/x"), 1001, 1000, 0o755);
        assert_eq!(a.len(), 1);
        assert!(a[0].contains("ALERT") && a[0].contains("server key"));
        assert!(a[0].contains("owned by user 1001"));
        assert!(a[0].contains("starts anyway"));
    }

    #[test]
    fn a_root_or_own_directory_is_quiet_and_a_sticky_one_owned_by_another_is_not() {
        assert!(dir_alerts("c", Path::new("/x"), 0, 1000, 0o755).is_empty());
        assert!(dir_alerts("c", Path::new("/x"), 1000, 1000, 0o700).is_empty());
        assert_eq!(
            dir_alerts("c", Path::new("/x"), 1001, 1000, 0o1777).len(),
            1
        );
    }

    #[test]
    fn a_writable_directory_owned_by_another_user_gets_both_alerts() {
        let a = dir_alerts("c", Path::new("/x"), 1001, 1000, 0o777);
        assert_eq!(a.len(), 2);
        assert!(a[0].contains("writable by group or other"));
        assert!(a[1].contains("owned by user"));
    }

    #[test]
    fn a_real_directory_of_the_current_user_does_not_alert_on_owner() {
        let d = dir(0o700);
        assert!(parent_dir_alerts_as(&files(&d), crate::tls::euid()).is_empty());
        let other = crate::tls::euid().wrapping_add(1);
        if other != 0 {
            assert_eq!(parent_dir_alerts_as(&files(&d), other).len(), 3);
        }
    }

    #[test]
    fn a_missing_directory_says_nothing_here() {
        let d = dir(0o700).join("gone");
        assert!(parent_dir_alerts(&files(&d)).is_empty());
    }
}

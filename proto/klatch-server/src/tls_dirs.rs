//! A start-time notice for the directory of each TLS file (#1641). The open of a certificate, key, CA or CRL file refuses a
//! symbolic link only in the last path component, and nothing checked the directory above it: a directory that group or
//! other can write, without the sticky bit, lets another user swap the file by a rename. The notice tells the operator;
//! it changes nothing the server accepts, so a server that starts today still starts. Only the directory that directly
//! holds the file is looked at (not every ancestor).

use crate::shown_path::shown_path;
use crate::tls::TlsFiles;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const GROUP_OR_OTHER_WRITE: u32 = 0o022;
const STICKY: u32 = 0o1000;

/// One ALERT line per file whose directory group or other can write without the sticky bit. A directory that cannot be
/// inspected says nothing here (opening the file reports that, with its own words).
pub fn parent_dir_alerts(files: &TlsFiles) -> Vec<String> {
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
        .filter_map(|(what, path)| {
            let dir = match path.parent() {
                Some(d) if !d.as_os_str().is_empty() => d,
                _ => Path::new("."),
            };
            let mode = std::fs::metadata(dir).ok()?.mode();
            (mode & GROUP_OR_OTHER_WRITE != 0 && mode & STICKY == 0).then(|| {
                format!(
                    "klatch-server: https: ALERT: the directory {} that holds the {what} is writable by group or other without the sticky bit (mode {:04o}): the file can be swapped by a rename; keep it in a directory only the server's user can write (the server starts anyway)",
                    shown_path(dir),
                    mode & 0o7777
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn dir(mode: u32) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "klatch-tls-dirs-{}-{mode:o}-{}",
            std::process::id(),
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
    fn a_missing_directory_says_nothing_here() {
        let d = dir(0o700).join("gone");
        assert!(parent_dir_alerts(&files(&d)).is_empty());
    }
}

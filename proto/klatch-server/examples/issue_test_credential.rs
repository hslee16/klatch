//! A test-only helper (#1123): issue a worker credential for one member in a throwaway store and print its token on
//! stdout, so the Python and TypeScript client suites can run their whole conformance scenario against the real
//! `klatch-server http` (every HTTP connection needs a credential, and `klatch worker issue` writes a key bundle, not
//! a token).
//!
//! Usage: `issue_test_credential MEMBER [CLEARANCE]` with `KLATCH_HOME` and `KLATCH_KEY_DIR` set. It is an example, so
//! it is never in a release archive, a wheel or the npm package, and it refuses to touch anything that is not a
//! throwaway store: the home must be a directory under the system temp directory (or /tmp) and the key directory must
//! be inside the home, so the live `~/.klatch` store and the Keychain are out of its reach by construction.

use std::path::{Path, PathBuf};

/// Resolve a path the way the OS will when the helper opens it: symlinks first, then the components that do not exist
/// yet. The longest prefix that exists (a symlink counts as existing, so a dangling one is found) is canonicalized with
/// the raw `..` still in it, which the OS applies after following a symlink. A `..` in the part that does not exist
/// yet cannot be resolved without guessing, so it, and any prefix that cannot be canonicalized, gives `None`.
fn resolve(p: &Path) -> Option<PathBuf> {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(p)
    };
    let comps: Vec<_> = abs.components().collect();
    let mut prefix = PathBuf::new();
    let mut known = 0;
    for (i, c) in comps.iter().enumerate() {
        prefix.push(c);
        if std::fs::symlink_metadata(&prefix).is_err() {
            break;
        }
        known = i + 1;
    }
    let mut out = comps[..known]
        .iter()
        .collect::<PathBuf>()
        .canonicalize()
        .ok()?;
    for c in &comps[known..] {
        match c {
            std::path::Component::ParentDir => return None,
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    Some(out)
}

/// Why this store is not a throwaway one, or `None` when it is.
fn refuse(home: &Path, key_dir: &Path, temp_roots: &[PathBuf]) -> Option<String> {
    let (Some(home), Some(key_dir)) = (resolve(home), resolve(key_dir)) else {
        return Some(
            "the home or key directory cannot be resolved (a `..` after a path that does not exist, or a broken link)"
                .to_string(),
        );
    };
    let roots: Vec<PathBuf> = temp_roots.iter().filter_map(|r| resolve(r)).collect();
    if !roots.iter().any(|r| home.starts_with(r) && home != *r) {
        return Some(format!(
            "{} is not a directory under a temp directory: this helper only works in a throwaway store",
            home.display()
        ));
    }
    if !key_dir.starts_with(&home) || key_dir == home {
        return Some(format!(
            "the key directory {} must be inside the throwaway home {}",
            key_dir.display(),
            home.display()
        ));
    }
    None
}

/// The variables that name an identity or redirect the store's key.
const IDENTITY_VARS: [&str; 2] = ["KLATCH_NAME", "KLATCH_IDENTITY_FILE"];

/// This program run again with the identity variables cleared. Standard streams are inherited.
fn scrubbed(exe: PathBuf, args: impl Iterator<Item = std::ffi::OsString>) -> std::process::Command {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    for v in IDENTITY_VARS {
        cmd.env_remove(v);
    }
    cmd
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let member = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: issue_test_credential MEMBER [CLEARANCE]"))?;
    let clearance = args.next().unwrap_or_else(|| "public".to_string());
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("{name} must be set to a throwaway directory"))
    };
    let (home, key_dir) = (var("KLATCH_HOME")?, var("KLATCH_KEY_DIR")?);
    let roots = [std::env::temp_dir(), PathBuf::from("/tmp")];
    if let Some(why) = refuse(&home, &key_dir, &roots) {
        anyhow::bail!("{why}");
    }
    // the identity of this process comes from the environment only: nothing else may redirect the store. A process
    // cannot clear its own environment without `unsafe`, so run again as a child that starts without them (#2481).
    if IDENTITY_VARS.iter().any(|v| std::env::var_os(v).is_some()) {
        let status = scrubbed(std::env::current_exe()?, std::env::args_os().skip(1)).status()?;
        std::process::exit(status.code().unwrap_or(1));
    }
    let store = klatch::member::custody::open_store(&klatch::member::db_path()?)?;
    let gateway =
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll);
    let spec = klatch::gateway::CredentialSpec {
        member: &member,
        clearance: &clearance,
        ttl: 3600,
        max_life: None,
        parent: None,
    };
    let token = gateway
        .admin_issue_credential(&klatch::domain::Principal::unattributed("launcher"), &spec)?;
    println!("{}", token.to_text().as_str());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_child_starts_without_the_identity_variables() {
        let cmd = scrubbed(PathBuf::from("x"), ["m".into()].into_iter());
        for v in IDENTITY_VARS {
            let set = cmd.get_envs().find(|(k, _)| *k == v);
            assert_eq!(set, Some((std::ffi::OsStr::new(v), None)), "{v}");
        }
    }

    fn roots() -> Vec<PathBuf> {
        vec![PathBuf::from("/tmp")]
    }

    #[test]
    fn a_home_and_key_directory_under_the_temp_directory_are_accepted() {
        assert_eq!(
            refuse(
                Path::new("/tmp/kh1/h"),
                Path::new("/tmp/kh1/h/keys"),
                &roots()
            ),
            None
        );
    }

    #[test]
    fn a_home_outside_the_temp_directory_is_refused() {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/nobody".into());
        let live = PathBuf::from(&home).join(".klatch");
        assert!(refuse(&live, &live.join("keys"), &roots()).is_some());
        assert!(
            refuse(
                Path::new("/var/lib/klatch"),
                Path::new("/var/lib/klatch/k"),
                &roots()
            )
            .is_some()
        );
    }

    #[test]
    fn the_temp_directory_itself_is_not_a_throwaway_home() {
        assert!(refuse(Path::new("/tmp"), Path::new("/tmp/keys"), &roots()).is_some());
    }

    #[test]
    fn a_key_directory_outside_the_home_is_refused() {
        assert!(refuse(Path::new("/tmp/kh1/h"), Path::new("/tmp/other"), &roots()).is_some());
        assert!(refuse(Path::new("/tmp/kh1/h"), Path::new("/tmp/kh1/h"), &roots()).is_some());
        assert!(
            refuse(
                Path::new("/tmp/kh1/h"),
                Path::new("/tmp/kh1/h/../../../etc"),
                &roots()
            )
            .is_some()
        );
    }

    #[test]
    fn a_dotdot_in_the_home_cannot_climb_out_of_the_temp_directory() {
        assert!(
            refuse(
                Path::new("/tmp/../etc/h"),
                Path::new("/tmp/../etc/h/keys"),
                &roots()
            )
            .is_some()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_dotdot_after_a_symlink_that_leaves_the_temp_directory_is_refused() {
        let base = std::env::temp_dir().join(format!("klatch-2885-{}", std::process::id()));
        let outside = base.join("outside");
        let root = base.join("root");
        std::fs::create_dir_all(outside.join("t")).unwrap();
        std::fs::create_dir_all(root.join("t")).unwrap();
        std::os::unix::fs::symlink(outside.join("t"), root.join("link")).unwrap();
        let roots = vec![root.clone()];
        // the OS resolves root/link/../x to outside/x, not root/x
        let home = root.join("link/../x");
        assert!(refuse(&home, &home.join("keys"), &roots).is_some());
        // a symlink that stays inside the root is fine
        std::os::unix::fs::symlink(root.join("t"), root.join("inner")).unwrap();
        let ok = root.join("inner/h");
        assert_eq!(refuse(&ok, &ok.join("keys"), &roots), None);
        // a dangling symlink is refused
        std::os::unix::fs::symlink(base.join("gone"), root.join("dangle")).unwrap();
        let d = root.join("dangle/h");
        assert!(refuse(&d, &d.join("keys"), &roots).is_some());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_normal_path_inside_the_temp_root_is_accepted() {
        let base = std::env::temp_dir().join(format!("klatch-2885-ok-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let home = base.join("new/h");
        let roots = vec![std::env::temp_dir()];
        assert_eq!(refuse(&home, &home.join("keys"), &roots), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}

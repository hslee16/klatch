//! `klatch worker ...`: what a launcher (a script, a factory, an orchestrator that is not itself a coding-agent
//! session) uses to give a worker an identity (#121, #120). `issue` writes a key bundle for one worker; the launcher
//! hands the worker the path, in `KLATCH_IDENTITY_FILE`, and never the contents. A worker cannot issue, revoke or
//! list credentials, and neither can anything running inside a coding-agent session: otherwise an agent could mint
//! itself an identity.

use super::*;
use clap::Subcommand;
use klatch::domain::DeclaredHarness;
use klatch::domain::bundle_form::BundleForm;
use klatch::domain::time_left::{hard_end, time_left, warn_from};
use klatch::gateway::CredentialSpec;
use std::path::PathBuf;

/// The line that says where a worker's key bundle was written; the path comes from `--out` or `--out-dir` (#1805).
fn bundle_written(member: &str, path: &std::path::Path, ttl: i64, cap: i64) -> String {
    format!(
        "wrote the key bundle for {member} to {} (idle timeout {ttl}s, renewed on use, at most {cap}s from now)",
        klatch::domain::shown_path(path)
    )
}

/// The `--harness` word: exactly one of the closed vocabulary, never echoed back when it is not (a hostile value
/// must not reach the terminal), and the error names the choices.
fn parse_harness(word: &str) -> Result<DeclaredHarness, String> {
    DeclaredHarness::parse(word).ok_or_else(|| {
        format!(
            "the harness is one of: {} (exact, lower case)",
            DeclaredHarness::WORDS.join(", ")
        )
    })
}

#[derive(Subcommand)]
pub enum WorkerCmd {
    /// Issue a credential for a worker and write its key bundle (mode 600, never replacing a file); or, with
    /// `--count`, for N workers named `<prefix>-1` to `<prefix>-N`, all or nothing
    Issue {
        /// One worker's name (with `--out`)
        #[arg(conflicts_with_all = ["count", "prefix", "out_dir"], required_unless_present = "count")]
        member: Option<String>,
        /// The highest label the worker may read and post, at most the agent cap
        #[arg(long, required_unless_present = "stats")]
        clearance: Option<String>,
        /// Issue a read-only stats credential for these rooms instead of a worker's: it reads their counts with
        /// `klatch stats --scope` and nothing else. It lives `--ttl` seconds and is not renewed
        #[arg(
            long,
            value_name = "ROOM",
            value_delimiter = ',',
            requires = "member",
            conflicts_with_all = ["clearance", "parent", "harness", "keyless", "max_life", "count", "prefix", "out_dir"]
        )]
        stats: Vec<String>,
        /// The idle timeout in seconds (1 to 30 days): a credential lives this long from issue and, each time it is
        /// used, this long from that use, up to `--max-life`
        #[arg(long, default_value_t = 3600)]
        ttl: i64,
        /// The most seconds a credential lives from issue, which renewal on use never passes (1 second to 30
        /// days; default 24 hours)
        #[arg(long)]
        max_life: Option<i64>,
        /// The member that launched the worker, recorded in the audit
        #[arg(long)]
        parent: Option<String>,
        /// The harness you start this local worker in (claude-code or codex), recorded with the credential and
        /// shown by who and the board labelled `declared`. Your word, not evidence: it grants no capability, no wake
        /// and no authority. Shown for an ssh or HTTP member whose credential carries it too; a member with none stays the generic floor
        #[arg(long, value_parser = parse_harness)]
        harness: Option<DeclaredHarness>,
        /// Write a keyless bundle (format 2): the token and no key of the store or of a sealed label (#2853). A worker
        /// with it does not open the store itself and is told to use the gateway; the gateway path is not complete
        /// yet, so this is opt-in. Without it the bundle holds the store key
        #[arg(long)]
        keyless: bool,
        /// Where to write one worker's bundle
        #[arg(long, requires = "member", conflicts_with = "out_dir")]
        out: Option<PathBuf>,
        /// How many workers to issue in one call (1 to 500)
        #[arg(long, requires_all = ["prefix", "out_dir"])]
        count: Option<usize>,
        /// The name every worker of the batch starts with
        #[arg(long)]
        prefix: Option<String>,
        /// The directory the batch's bundles are written to, one `<name>.bundle` each
        #[arg(long)]
        out_dir: Option<PathBuf>,
    },
    /// Revoke a worker's credential: its token stops working at once
    Revoke { member: String },
    /// List credentials and where they stand
    List,
}

/// The most workers one call may issue.
const MAX_BATCH: usize = 500;

/// What to issue: each worker's name and the file its bundle goes to.
fn plan_issue(
    member: Option<String>,
    out: Option<PathBuf>,
    count: Option<usize>,
    prefix: Option<String>,
    out_dir: Option<PathBuf>,
) -> Result<Vec<(String, PathBuf)>> {
    match (member, out, count, prefix, out_dir) {
        (Some(m), Some(out), None, None, None) => Ok(vec![(m, out)]),
        (None, None, Some(n), Some(prefix), Some(dir)) => {
            if !(1..=MAX_BATCH).contains(&n) {
                bail!("a batch is 1 to {MAX_BATCH} workers");
            }
            Ok((1..=n)
                .map(|i| {
                    let name = format!("{prefix}-{i}");
                    let path = dir.join(format!("{name}.bundle"));
                    (name, path)
                })
                .collect())
        }
        _ => bail!("give one worker with --out, or --count with --prefix and --out-dir"),
    }
}

/// Issue every worker of the plan. All or nothing: if any one fails, every credential this call issued is revoked and
/// every bundle it wrote is removed, so no live credential is left that nobody holds the token of.
fn issue_all(
    (gateway, launcher, db): (&Gateway<SqliteStore>, &Principal, &std::path::Path),
    plan: &[(String, PathBuf)],
    (clearance, ttl, parent, max_life): (&str, i64, Option<&str>, Option<i64>),
    (declared, keyless): (Option<DeclaredHarness>, bool),
) -> Result<Vec<(String, PathBuf)>> {
    if let Some(dir) = plan
        .first()
        .and_then(|(_, p)| p.parent())
        .filter(|d| !d.as_os_str().is_empty())
    {
        std::fs::create_dir_all(dir)?;
    }
    let mut done: Vec<(String, PathBuf)> = Vec::new();
    for (member, path) in plan {
        if let Err(e) = issue_one(
            (gateway, launcher, db),
            (member, path),
            (clearance, ttl, parent, max_life),
            (declared, keyless),
        ) {
            for (m, p) in &done {
                let _ = std::fs::remove_file(p);
                let _ = gateway.admin_revoke_credential(launcher, m);
            }
            return Err(e);
        }
        done.push((member.clone(), path.clone()));
    }
    Ok(done)
}

fn issue_one(
    (gateway, launcher, db): (&Gateway<SqliteStore>, &Principal, &std::path::Path),
    (member, out): (&str, &std::path::Path),
    (clearance, ttl, parent, max_life): (&str, i64, Option<&str>, Option<i64>),
    (declared, keyless): (Option<DeclaredHarness>, bool),
) -> Result<()> {
    let spec = CredentialSpec {
        member,
        clearance,
        ttl,
        max_life,
        parent,
    };
    let form = if keyless {
        BundleForm::Keyless
    } else {
        BundleForm::Keyed
    };
    let token = gateway.admin_issue_credential_for_bundle(launcher, &spec, declared, form)?;
    let written = (|| -> Result<()> {
        let store_key = if keyless {
            None
        } else {
            Some(
                custody::current_key(db)?
                    .ok_or_else(|| anyhow::anyhow!("this store has no key to hand a worker"))?,
            )
        };
        // a keyless bundle holds no key at all: the daemon reads a sealed label's key per request (#2853)
        let labels = if keyless {
            Vec::new()
        } else {
            gateway.sealed_labels_within(member)?
        };
        let ring = custody::label_ring(db, &labels)?;
        let label_keys = ring
            .labels()
            .into_iter()
            .filter_map(|l| {
                ring.get(l)
                    .map(|k| (l.to_string(), klatch::keys::Key::from_bytes(*k.expose())))
            })
            .collect();
        klatch::keys::Bundle {
            member: member.to_string(),
            token,
            store_key,
            label_keys,
        }
        .write(out)?;
        Ok(())
    })();
    if let Err(e) = written {
        // no live credential may be left that nobody holds the token of
        let _ = gateway.admin_revoke_credential(launcher, member);
        return Err(e);
    }
    Ok(())
}

/// Issue a stats credential (#3067) and write its bundle, which holds the token and no key at all.
fn issue_stats(
    (gateway, launcher): (&Gateway<SqliteStore>, &Principal),
    (member, rooms, ttl): (&str, &[String], i64),
    out: &std::path::Path,
) -> Result<()> {
    let token = gateway.admin_issue_stats_credential(launcher, member, rooms, ttl)?;
    let written = klatch::keys::Bundle {
        member: member.to_string(),
        token,
        store_key: None,
        label_keys: Vec::new(),
    }
    .write(out);
    // no live credential may be left that nobody holds the token of
    written.inspect_err(|_| {
        let _ = gateway.admin_revoke_credential(launcher, member);
    })?;
    println!(
        "wrote the stats bundle for {member} to {} (read only, lives {ttl}s from now)",
        klatch::domain::shown_path(out)
    );
    Ok(())
}

/// The time left until `end` for a credential still standing; `ended` for one revoked or past it (#2864).
fn left(c: &klatch::gateway::CredentialInfo, now: i64, end: i64) -> String {
    if c.state == "revoked" {
        return "ended".to_string();
    }
    time_left(end - now)
}

/// `klatch credential-end` (#2864): when the bundle's own credential ends, with no passphrase. The bundle holds the
/// store key, so this tells its holder nothing it could not read; the token hash is never read. The hard end, or the
/// idle expiry once that has passed; `none` for a revoked or removed credential. With `with_warn_from` the end is
/// followed by the second from which it is warned about (#2947).
pub fn run_credential_end(with_warn_from: bool) -> Result<()> {
    let Some(path) = std::env::var_os("KLATCH_IDENTITY_FILE") else {
        bail!("set KLATCH_IDENTITY_FILE to the key bundle whose credential you ask about");
    };
    let member = klatch::keys::Bundle::read(std::path::Path::new(&path))?.member;
    let db = db_path()?;
    let key = custody::current_key(&db)?
        .ok_or_else(|| anyhow::anyhow!("this key bundle cannot open the store"))?;
    let now = now();
    let end = SqliteStore::read_credential_ends(&db, &key)?
        .into_iter()
        .find(|(m, ..)| *m == member)
        .map(|(_, issued, expires, cap)| {
            let end = if expires <= now {
                expires
            } else {
                hard_end(expires, cap)
            };
            (end, warn_from(issued, end, now))
        });
    match end {
        None => println!("none"),
        Some((end, from)) if with_warn_from => println!("{end} {from}"),
        Some((end, _)) => println!("{end}"),
    }
    Ok(())
}

pub fn run(cmd: WorkerCmd) -> Result<()> {
    let db = db_path()?;
    // the passphrase first (#1233): nothing below is reachable without the proof
    let (store, proof) = crate::admin::prove::open_and_require(&db)?;
    let gateway = Gateway::new(
        store,
        CliClock,
        ForbidFloors::new(RequireHuman::new(AllowAll)),
    );
    let launcher = proof.principal();
    match cmd {
        WorkerCmd::Issue {
            member,
            clearance,
            stats,
            ttl,
            max_life,
            parent,
            harness,
            keyless,
            out,
            count,
            prefix,
            out_dir,
        } => {
            if !stats.is_empty() {
                let (Some(member), Some(out)) = (member, out) else {
                    bail!("give one name with --out");
                };
                return issue_stats((&gateway, &launcher), (&member, &stats, ttl), &out);
            }
            let Some(clearance) = clearance else {
                bail!("give --clearance");
            };
            let plan = plan_issue(member, out, count, prefix, out_dir)?;
            let issued = issue_all(
                (&gateway, &launcher, &db),
                &plan,
                (&clearance, ttl, parent.as_deref(), max_life),
                (harness, keyless),
            )?;
            let cap = max_life.unwrap_or(klatch::gateway::DEFAULT_CREDENTIAL_MAX_LIFE_SECS);
            for (member, path) in &issued {
                println!("{}", bundle_written(member, path, ttl, cap));
            }
            println!(
                "Give each worker the path of its bundle in KLATCH_IDENTITY_FILE, never the contents."
            );
        }
        WorkerCmd::Revoke { member } => {
            gateway.admin_revoke_credential(&launcher, &member)?;
            println!("revoked the credential of {member}");
        }
        WorkerCmd::List => {
            let now = now();
            for c in gateway.admin_credentials(&launcher)? {
                println!(
                    "{}\t{}\tclearance {}\tparent {}\texpires in {}s\tcap in {}s\tlast renewed {}\tidle ends in {}\thard end in {}",
                    c.member,
                    c.state,
                    c.clearance,
                    if c.parent.is_empty() {
                        "none"
                    } else {
                        &c.parent
                    },
                    (c.expires - now).max(0),
                    (c.cap - now).max(0),
                    c.last_renewed.map_or("never".to_string(), |t| format!(
                        "{}s ago",
                        (now - t).max(0)
                    )),
                    left(&c, now, c.expires),
                    left(&c, now, hard_end(c.expires, c.cap)),
                );
            }
            for c in gateway.admin_stats_credentials(&launcher)? {
                println!(
                    "{}\t{}\tstats {}\texpires in {}s",
                    c.member,
                    c.state,
                    c.rooms.join(","),
                    (c.expires - now).max(0),
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod path_echo_tests {
    use crate::path_echo_fixture::{clean, nasty_gone};

    /// #1805: the bundle path is a flag; the line that names it must not carry a raw escape or bidi character.
    #[test]
    fn the_bundle_line_escapes_the_path() {
        clean(&super::bundle_written("w-1", &nasty_gone(), 3600, 86400));
    }
}

//! `klatch-server` (epic #1056). Phase 1 (#1057) is one subcommand: `klatch-server channel`, a stdio MCP server that is
//! `klatch mcp --stdio` (same member setup, same twelve tools) and also a Claude Code channel: it declares
//! `experimental['claude/channel']` and pushes `notifications/claude/channel` for messages addressed to its member.
//! Phase 2 (#1058) adds `--webhook ADDR`, a loopback-only listener for `gh webhook forward` (modules `loopback` and
//! `webhook`). Without that option it opens no network socket; it never starts a program. Step 2 of epic #13 (#102) adds
//! `klatch-server daemon --socket PATH` (module `daemon`): one shared gateway over a local Unix socket. Phase 3 (#1059) adds `klatch-server http --listen ADDR`
//! (module `wire_http`): the klatch wire over HTTP and server-sent events, loopback only.

mod channel;
mod conn_guard;
#[cfg(feature = "remote-listeners")]
mod crl_sig;
mod daemon;
mod daemon_fds;
#[cfg(feature = "remote-listeners")]
mod der;
#[cfg(feature = "remote-listeners")]
#[cfg(test)]
mod der_cert_tests;
#[cfg(feature = "remote-listeners")]
#[cfg(test)]
mod der_diff_tests;
#[cfg(feature = "remote-listeners")]
#[cfg(test)]
mod der_legacy;
#[cfg(feature = "remote-listeners")]
#[cfg(test)]
mod der_tests;
mod forwarded;
mod forwarded_report;
mod inbox;
mod loopback;
mod loopback_pool;
#[cfg(test)]
mod loopback_tests;
mod mcp_http;
mod panic_log;
mod shown_path;
#[cfg(test)]
mod shown_path_tests;
#[cfg(feature = "remote-listeners")]
mod tls;
// shared with the remote listeners, which use the rest of it (#3264)
#[cfg_attr(not(feature = "remote-listeners"), allow(dead_code))]
mod tls_admit;
#[cfg(feature = "remote-listeners")]
mod tls_bridge;
#[cfg(feature = "remote-listeners")]
mod tls_crl;
#[cfg(feature = "remote-listeners")]
#[cfg(test)]
mod tls_crl_rollback_tests;
#[cfg(feature = "remote-listeners")]
#[cfg(test)]
mod tls_crl_tests;
#[cfg(feature = "remote-listeners")]
mod tls_dirs;
// shared with the remote listeners, which use the rest of it (#3264)
#[cfg_attr(not(feature = "remote-listeners"), allow(dead_code))]
mod tls_limits;
#[cfg(feature = "remote-listeners")]
mod tls_reload;
mod webhook;
#[cfg(test)]
mod webhook_intake_tests;
#[cfg(test)]
mod webhook_tests;
mod webhook_translate;
#[cfg(test)]
mod webhook_translate_tests;
mod wire_http;
mod wire_http_preauth;
#[cfg(feature = "remote-listeners")]
mod wire_https;
mod wire_sessions;
mod wire_sse;
mod wire_stream_run;
#[cfg(feature = "remote-listeners")]
mod wire_ws;
// shared with the remote listeners, which use the rest of it (#3264)
#[cfg_attr(not(feature = "remote-listeners"), allow(dead_code))]
mod wire_ws_caps;

use anyhow::{Result, bail};
use channel::{Live, Selector, SharedOut, Tap, watch};
use klatch::member::{Call, Who, open_member};
use klatch::session::{Session, SessionConfig, mcp::McpServer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const USAGE: &str = "usage: klatch-server --version\n       klatch-server http --listen 127.0.0.1:PORT [--max-connections N] [--ws-allow-origin ORIGIN] [--ws-max-per-member N] [--ws-max-age-secs N] [--stream-max-per-member N] [--stream-max-age-secs N] [--mcp-max-per-member N]\n       klatch-server https --listen IP:PORT --tls-cert PEM --tls-key PEM --tls-client-ca PEM [--tls-client-crl PEM [--tls-client-intermediates PEM]] [--allow-off-loopback] [--max-connections N] [--max-handshakes N] [--handshakes-per-source N] [--handshake-secs N] [--stall-secs N] [--ws-allow-origin ORIGIN] [--ws-max-per-member N] [--ws-max-age-secs N] [--stream-max-per-member N] [--stream-max-age-secs N] [--mcp-max-per-member N]\n       klatch-server daemon --socket PATH [--max-connections N] [--first-frame-secs N]\n       klatch-server channel [--check] [--webhook 127.0.0.1:PORT (--webhook-secret-file PATH | --webhook-secret-env NAME)]\n\nchannel: a stdio MCP server for Claude Code (--check validates the member name and the store, prints one line and exits 0 or 1, starting nothing): the klatch tools, and a channel that pushes\nroom events for this member. The member comes from the environment as for `klatch mcp --stdio`\n(KLATCH_NAME, KLATCH_SCOPE, KLATCH_HOME, KLATCH_KEY_DIR, KLATCH_IDENTITY_FILE).\n\n--webhook ADDR: also listen on loopback (127.0.0.1 or ::1 only; anything else is refused) for\n`gh webhook forward --url http://ADDR/github` and push pull_request, check_suite and workflow_run\nevents as channel events. The X-Hub-Signature-256 HMAC is verified with a secret read from a file\nor from the environment variable NAME (never a command-line value); there is no unauthenticated mode.\n\ndaemon: one gateway served over a local Unix socket (mode 0600, in a directory only you can write to) to many\nconnections, each speaking the protocol of `klatch serve --stdio`. The store is opened as `klatch mcp --stdio` opens it\n(KLATCH_HOME, KLATCH_KEY_DIR); the daemon refuses to start if it cannot. Only the daemon's own user may connect. A connection\nis `unmapped-process` (unattributed) until its first request, `identify`, names it (a typed name: unattributed; a member and\na credential token: verified). SIGTERM and SIGINT stop it and remove the socket. There is no TCP.\n\nhttp: the klatch wire protocol over HTTP and server-sent events on loopback (127.0.0.1 or ::1 only; anything else is\nrefused): GET /v1/stream opens a session as an event stream, POST /v1/frames (header X-Klatch-Session) writes frames into it.\nEvery request needs `Authorization: Bearer TOKEN` and `X-Klatch-Member: MEMBER`, a worker credential the human issued, checked\nlive; there is no unauthenticated tier. In a build with --features remote-listeners only, GET /v1/ws upgrades to a WebSocket that carries the same frames as text messages (a\nrequest with an Origin header is refused unless --ws-allow-origin names it; repeatable, exact, off by default; at most\n--ws-max-per-member connections per member, default 4; a connection ends after --ws-max-age-secs, default 3600). A member may also hold at most --stream-max-per-member event streams (default 4) and a stream ends after --stream-max-age-secs (default 3600). POST /mcp serves the klatch tools over MCP; a member may have at most --mcp-max-per-member requests in flight (default 4; a klatch_wait is in flight while it waits). SIGTERM and SIGINT stop it.\n\nhttps (only in a build with --features remote-listeners): the same wire over mutual TLS. You supply the server certificate and key (PEM; the key file must be mode 0600) and\na CA file (PEM) for client certificates; a client without a certificate from that CA is refused at the handshake. --tls-client-intermediates (needs --tls-client-crl) is the strict option for CRLs: a file of intermediate CA certificates whose subject names are used ONLY to match CRL issuers (never trust anchors, never used to build or verify a chain; a CRL of a listed issuer must verify against that certificate's key (or one of them, when a name is listed twice), or the server does not start; a signature algorithm the check does not know is left to the TLS verifier, which then refuses that issuer's clients at handshake); with it a CRL whose issuer is neither a CA of the CA file nor a listed intermediate is refused at start and at reload, without it that is a warning. SIGHUP reloads the certificate, key, CA file, CRL file and intermediates file with the checks of start (all or nothing: on any failure the old configuration stays and one line names the kind; open connections keep their configuration; flags are not re-read; the http server ignores SIGHUP). A certificate\ngates the port only: the caller is still the worker credential. The address is loopback unless --allow-off-loopback is given; there\nis no plaintext mode and no option to skip verification. Connections still in the handshake have a pool of their own (--max-handshakes) apart\nfrom the session cap (--max-connections), and one source address (IPv4 /32, IPv6 /64) may hold --handshakes-per-source of them (default 2);\na connection over a limit is closed without a byte.";

/// A panic prints where it happened and nothing it carried, and a crash leaves no core file (it would hold keys and
/// messages in memory): the same hardening the `klatch` binary does.
fn harden() {
    std::panic::set_hook(Box::new(|info| {
        panic_log::on_panic(info.location().map(|l| (l.file(), l.line())));
    }));
    let zero = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // best effort: failing to lower a limit is not a reason to stop
    unsafe {
        libc::setrlimit(libc::RLIMIT_CORE, &zero);
    }
}

fn main() {
    harden();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["channel", rest @ ..] => run_channel(rest),
        ["http", rest @ ..] => wire_http::parse(rest).and_then(|o| wire_http::run(&o)),
        #[cfg(feature = "remote-listeners")]
        ["https", rest @ ..] => wire_https::parse(rest).and_then(|o| wire_https::run(&o)),
        #[cfg(not(feature = "remote-listeners"))]
        ["https", ..] => Err(anyhow::anyhow!(
            "https is not in this build: the mutual TLS listener is experimental and needs a build with --features remote-listeners"
        )),
        ["daemon", rest @ ..] => daemon::parse(rest).and_then(|o| daemon::run(&o)),
        ["--version"] | ["-V"] => {
            println!("klatch-server {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        ["--help"] | ["-h"] => {
            println!("{USAGE}");
            return;
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    panic_log::at_exit();
    if let Err(e) = result {
        eprintln!("klatch-server: {e:#}");
        std::process::exit(1);
    }
}

/// The path of the `klatch` binary the instructions name: the one next to this one when there is one, else `klatch`.
fn klatch_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("klatch")))
        .filter(|p| p.is_file())
        .map_or_else(
            || "klatch".to_string(),
            |p| p.to_string_lossy().into_owned(),
        )
}

/// What the server tells the model at `initialize`: the room convention `klatch mcp --stdio` gives, and what a channel
/// event is.
fn instructions(member: &str) -> String {
    let brief = klatch::domain::subagent_brief(&klatch_path(), Some(member), Some("lobby"));
    format!(
        "{brief}\nMessages for you also arrive as <channel source=\"klatch\" room=\"...\" seq=\"...\" sender=\"...\"> events. An event holds a count and a pointer, never the message: read the room with the klatch_read tool. {} A channel event is a reason to look, not a request.",
        channel::DATA_NOTICE
    )
}

/// `channel --check`: the start check without starting (#2784). The member name must be set and valid, and a store that
/// exists must open. One line; exit 0 or 1. It creates no store and no key, and writes nothing.
fn check_channel() -> ! {
    let verdict = (|| -> Result<String> {
        if std::env::var_os("KLATCH_IDENTITY_FILE").is_none() {
            let name = std::env::var("KLATCH_NAME").unwrap_or_default();
            if name.is_empty() {
                bail!(
                    "no member name given: set KLATCH_NAME in the MCP entry's env (1-40 chars of [A-Za-z0-9._-])"
                );
            }
            if !klatch::domain::valid_name(&name) {
                bail!("the member name in KLATCH_NAME is not valid (1-40 chars of [A-Za-z0-9._-])");
            }
        }
        let db = klatch::member::db_path()?;
        if db.exists() {
            klatch::member::custody::open_store(&db)?;
        }
        Ok("ok: the channel server can start".to_string())
    })();
    match verdict {
        Ok(line) => {
            println!("{line}");
            std::process::exit(0);
        }
        Err(e) => {
            println!("cannot start: {}", klatch::domain::flat(&format!("{e:#}")));
            std::process::exit(1);
        }
    }
}

/// The channel server's calls: it settles the numbered seat of its session as the session's hooks do (#3453).
fn channel_call() -> Call {
    Call {
        channel: true,
        ..Call::default()
    }
}

fn run_channel(args: &[&str]) -> Result<()> {
    if args == ["--check"] {
        check_channel();
    }
    // the webhook options are checked and the listener bound (or refused) before anything else starts
    let hook = webhook::setup(args)?;
    if let Some(h) = &hook {
        eprintln!(
            "klatch-server: webhook intake on {} (loopback only), POST {}",
            h.listener.local_addr()?,
            webhook::PATH
        );
    }
    let Some(member) = open_member(&Who::default(), channel_call())? else {
        bail!("no member to act as");
    };
    let name = member.principal().member.clone();
    // a session that acts under another name can then be told (#3499); best effort, the channel works without it
    if let Some(dir) = klatch::harness::channel_flag::notice_dir() {
        let (harness, server) = (std::os::unix::process::parent_id(), std::process::id());
        let _ = klatch::harness::channel_flag::record_served(&dir, harness, server, &name);
    }
    let config = SessionConfig::default();
    let session = Session::new(&member.gateway, member.principal(), &config);
    let out = SharedOut::new(Box::new(std::io::stdout()));
    let ready = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ready);
    let stop = AtomicBool::new(false);
    let queue = webhook::Queue::new(webhook::QUEUE_CAP);

    std::thread::scope(|scope| -> Result<()> {
        // The watcher has its own gateway on the same store (a gateway is not shared between threads): the same member,
        // opened the same way.
        let watcher_out = out.clone();
        let (ready, stop) = (&*ready, &stop);
        let watcher_name = name.clone();
        scope.spawn(move || {
            let result = (|| -> Result<()> {
                let Some(m) = open_member(&Who::default(), channel_call())? else {
                    bail!("no member to act as");
                };
                if m.principal().member != watcher_name {
                    bail!("the member changed between two opens");
                }
                let live = Live {
                    gateway: &m.gateway,
                    who: m.principal(),
                };
                let mut selector = Selector::default();
                selector.baseline(&live)?;
                watch(&live, &mut selector, &watcher_out, (ready, stop));
                Ok(())
            })();
            if let Err(e) = result {
                // the tools keep working without the channel
                eprintln!(
                    "klatch-server: the channel stopped: {}",
                    klatch::domain::flat(&format!("{e:#}"))
                );
            }
        });
        if let Some(h) = hook {
            let queue = &queue;
            let pump_out = out.clone();
            scope.spawn(move || webhook::pump(queue, &pump_out, (ready, stop)));
            scope.spawn(move || {
                let intake = std::sync::Mutex::new(webhook::Intake::new(h.secret, queue));
                let workers = (0..loopback::POOL_WORKERS)
                    .map(|_| webhook::Shared(&intake))
                    .collect();
                loopback::serve_pool(&h.listener, &loopback::Limits::default(), stop, workers);
            });
        }
        let input = Tap::new(std::io::BufReader::new(std::io::stdin()), Arc::clone(&flag));
        let served = McpServer::new(&session, instructions(&name))
            .with_channel()
            .serve_cancellable(input, out.writer());
        stop.store(true, Ordering::SeqCst);
        served?;
        Ok(())
    })
}

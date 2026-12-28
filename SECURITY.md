# Security

klatch is a **public local-only pre-release**: a scoped MVP, **not a 1.0**, with **no outside security review**
(planned for the first unmarked release, #167). **Do not put sensitive data in it.** It runs on one machine for one
person and their agents. Remote transports (TLS, mutual TLS, an HTTPS front end, a reverse proxy, WebSocket, gRPC,
exposing `klatch-server` to other machines) are not part of this release (an experimental mutual TLS listener and a WebSocket
route are in the source, compiled only with `--features remote-listeners`, unreviewed and unsupported); the README lists what is in and out of scope.
Supported versions: the newest release only, the current practice and not a policy (#460).

## What is protected

- **At rest.** The store is encrypted with SQLCipher (AES-256, authenticated per page) under a random 256-bit key. A
  copied file, a leaked backup or a synced folder shows no message, room name, sender name or time, and a changed page
  is detected. A plaintext database found at the store path is never adopted silently (#2245): anyone who can write that
  file could plant forged rows that klatch would encrypt and trust, so klatch refuses, changes nothing and makes no key. A
  database from an earlier release is converted only when you consent for one command with `KLATCH_MIGRATE_PLAINTEXT=1`:
  klatch first copies the plaintext to `<store>.plaintext-backup-*` (mode 0600, never over an earlier copy; delete it once
  you have checked the store), prints a notice on stderr, converts in place, checks the copy, and overwrites and removes
  the plaintext it was converting. The refusal says "replaced" when this store already has a key. It cannot tell a
  genuine old store from a planted one: the consent is your statement that you wrote that file. The store's files are also private on Unix (#2148): a directory klatch makes is 0700, and
  the database, its `-wal`, `-shm` and `-journal` files and the wake lock files are 0600 whatever the umask. An older
  install's files are tightened the next time klatch opens the store; a `KLATCH_HOME` directory you made yourself is not
  changed, and `klatch doctor` warns while others can read the directory or a file, with the `chmod` commands.
- **Keys.** On macOS the key is in a file readable only by you (the Keychain asks for a password whenever a program it
  has not seen reads an item, and an unsigned build is a new program each time, #480; an older login Keychain item is
  read once, within 5 seconds, to migrate an install that predates 2026-11-14, never written again, and deleted when you run `klatch admin rotate-key` so a revoked key does not stay there; if the Keychain cannot be asked, klatch says which item to remove by hand, #2250). On Linux it is
  in the Secret Service where there is one, or in a file readable only by you (unattended workers, and machines without
  a keystore). On Linux, what was tested (in containers, Debian 12, aarch64, `proto/linux-keys/run.sh`): GNOME Keyring
  through `secret-tool` on a session bus works, including replacing and deleting a key, and the key never appears on a
  command line; with no session bus, or an address that points nowhere, klatch keeps the key in a file in a 0700
  directory with mode 0600 and warns (`klatch doctor` shows the warning); a key file or a worker's key bundle is opened once, never through a symbolic link, and judged on that open file: it must be a regular file owned by you that no other user can read, so a symbolic link, a FIFO, another user's file or a file with a group or other bit is refused (#2252); a locked keyring with no display to unlock it
  fails within seconds with a reason and writes no key file, and so does a bus with no login collection (both read as a
  locked-keyring error, never as "no key"). On a box without `busctl` (Alpine, minimal containers) the lock state is asked
  through `dbus-send`; tested with GNOME Keyring in an Alpine container on aarch64 (#563). With neither tool, a locked
  keyring cannot be told from an empty one: an existing store still gets no new key, but a revoke can report success
  while the key stays. KWallet (`ksecretd`) and KeePassXC 2.7.10 were also run in
  containers (arm64, and x86_64 under emulation) with scripted clicks on their dialogs (#563). **Known limit, KeePassXC:**
  with KeePassXC as the Secret Service provider and an unlocked database with a group exposed, KeePassXC raises an
  Access Request dialog on every read of the key. A headless hook cannot answer it, so klatch waits about 10 seconds
  and then falls back to the key file. A locked database fails closed with the locked-keyring error and no key file
  (fixed in PR #2236; before it, the 10 second hang fell back to a key file). Recommended: use GNOME Keyring or
  KWallet, or approve Allow All for klatch in KeePassXC (measured: "Allow All & Future" with Remember ticked let one
  read pass, but the next `secret-tool` process asked again, so this may not remove the prompt; a setting that turns
  the dialog off was not found). Measured in a Docker container with the dialogs driven by a script, on arm64 and
  emulated x86_64 (on x86_64 the script's click on Allow All did not land, so that row is not verified there). Not
  verified: a real desktop with a person answering, other KeePassXC versions, where the key went after the fallback
  (#2219, #563). The key is never put in the environment, on a command
  line, in a log or in a crash report. klatch zeroes its own copy of the key when it is dropped, on a best effort basis: plain copies remain for a short time in places such as the SQL text that sets the store key, the recovery code string and the buffer that hashes a credential, and the SQLCipher setting that wipes its own memory is off, so a process that can read klatch's memory or swap can still find key material (a same-user threat, out of scope below). A recovery code
  (`klatch admin recovery`) restores it; with neither the keystore entry nor the code the data is gone. A key file is only ever made in an absolute directory: `$XDG_STATE_HOME/klatch/keys` when that is an absolute path (an empty or relative value is ignored), else `$HOME/.local/state/klatch/keys`; with neither, klatch refuses and says why instead of using the current directory (#2251).
- **Administering, launching and the keystore (the admin passphrase, #1233).** Every `klatch admin` command, every
  launcher command (`worker`, `anchor`, `run`, `judge`) and every act on the key or the store file (`recovery`,
  `recover`, `seal-label`, `rotate-key`, `rotate-label-key`, `backup`, `restore`, `export`, the archive commands) asks
  for the admin passphrase, typed at a real terminal with echo off. `klatch admin init-passphrase` sets it (twice, at
  least 10 characters); only an Argon2id verifier (19 MiB, 2 passes, the parameters recorded in the stored value so
  they can be raised) is kept, in the store's policy, never the passphrase. It is never read from the environment,
  an argument, a file or a pipe: standard input counts only when it is a terminal, else the controlling terminal.
  A process with no terminal at all (a detached or double-forked process, a script with no controlling terminal and
  none on standard input) has nothing to ask on and is refused. `setsid` alone is not a defence: a program that
  gives itself a pseudo-terminal of its own can be asked like anyone and is then refused for not knowing the
  passphrase. A program started from YOUR terminal shares it, so it can still make a prompt appear there even when
  it pipes its own standard input; it cannot answer it, and it cannot confirm for you (the typed-back confirmation
  of a destructive act is read from the terminal, never from a pipe) or feed `klatch admin shell` (which refuses
  unless standard input is itself a terminal). The prompt names the exact command it approves (`admin close
  lobby`; the shell says it opens an unlock window for ALL admin and launcher commands): read it, and type the
  passphrase only for a command you asked for.
  Commands that print a secret or stored text (`admin recovery`, `export`, `run-archive`, `rotate-key`,
  `rotate-label-key`, `audit`, `refusals`, `review-queue`, `scrub-list`, `archives`, `stats`) refuse before any prompt unless
  three things hold: standard output is this process's controlling terminal; it is the SAME terminal device (compared
  with `fstat`: device, inode, terminal) as the one the passphrase and the confirmation are read from and written to;
  and standard error is that terminal or `/dev/null`. `klatch admin shell` needs standard input and output to be one
  controlling terminal. What this stops: output sent to a pipe, a file or a pty that is not the terminal you are
  typing at, including a pty a program made in a session of its own while your terminal supplies the prompt. What it
  does not stop: a program that hosts or relays the terminal you type at, so that the prompt, your typing and the
  output all pass through it. `recovery` also asks for a typed confirmation that names what it confirms. Text from arguments is shown as printable ASCII only (everything else
  as `?`), a recovery code is never shown (decided from the parsed `recover` command, whatever flags come before it), and the prompt names the
  store file. The whole command is shown, every word of it, and never cut; a command over 800 characters (with the store file) is refused before anything is asked or charged, so a flag behind a long value cannot be hidden (#2259). Residual, said plainly: a passphrase or recovery code typed into a terminal that a program hosts or
  relays (a pty it owns and shows you, a screen it forwards) is captured, and these checks cannot prevent a relay of
  the whole terminal. The defence that remains is you reading what the prompt names and typing the passphrase only
  for a command you asked for. A worker or agent started from your terminal can cause the prompt to appear but cannot
  answer it: the prompt names the exact command and you decide (#1276; the old worker and agent refusals went with
  #1233, and the passphrase is the proof). A program that hosts or relays the whole terminal is the documented residual
  above (#1261 covers the other stated limits). While `klatch admin shell` is open, a program that shares its terminal
  may inject keystrokes (TIOCSTI, where the OS allows it) and run admin and launcher commands without a prompt; the
  60 second default window keeps that short, and klatch does not probe for TIOCSTI (#1280). `worker issue` writes a bundle to the path it is given and is not covered (#1282); `anchor github`
  reads its events from standard input and the prompt cannot show them (#1279); an open `klatch admin shell` window
  on a shared terminal is exposed to injected keystrokes (#1280; see below). A wrong passphrase is charged before it is checked, so many processes guessing at once each cost one:
  three are free, then 30 seconds, doubling, up to 15 minutes, and the right one is refused while the wait runs. The count is kept per controlling terminal (#1274), named by its session alone (`tty/s<session>`, #2050), so the same terminal reached through standard input, output, error or `/dev/tty` is one count and no name lookup can fail into a fresh one: a program with a pseudo-terminal of its own that fails on purpose locks only that terminal, not yours. A program that opens new terminals gets a counter of its own each time, so the limit slows guesses from one terminal and does not bound a program that makes many. What makes that visible is an alarm (#1310), never a lockout: when 50 failures (passphrase or recovery code) fall inside a rolling 24 hours across all terminals, the proof path writes one `proof-failed-many` audit row (the count, the number of distinct terminals and the window; nothing typed) and `klatch doctor` warns while the count stays at or above 50. It locks nothing and adds no delay, so a program cannot use it to lock you out; it only means a slow guesser is seen. Said plainly: a recovery code carries 256 bits, so the alarm detects misbehaviour and is not a defence against guessing; the defence is the size of the code. Wrong guesses at the recovery code of `recover` and `restore` on an unreadable store (#1552) are kept in a file beside the store and reach the audit, and so the alarm, only after a later recovery succeeds without the store and the store then opens; guesses that never succeed are never counted, stay visible only in that file, and `klatch doctor` warns with the count of unsettled attempts (it reads that file alone, so it also works when the store cannot be read). The
  audit keeps `proof-ok`, `proof-failed` with a count, and the other rows, never an attempt. The comparison is
  constant time. Once proved, a command is the principal `human` (`Verified`, a name no member may take), and a guard
  that accepts nothing else decides every act; the admin agent role is unchanged (it acts inside its allowlist and
  never edits a floor). One `klatch` command is one process, so each command asks. `klatch admin shell` is the one
  long-lived process: it asks once and holds an unlock window (60 seconds by default, `klatch admin unlock-window`
  sets 10 to 1800 seconds) in its own memory and nowhere else; no file, environment variable or token carries it, a
  child or another `klatch` starts locked, and changing the passphrase voids it. If you forget the passphrase,
  `klatch admin reset-passphrase` takes the store's recovery code (`klatch admin recovery` shows it; keep it) and sets
  a new one; whoever holds that code can already restore the key and read the store, so it gives them nothing more.
  The verifier lives in the encrypted store, so when the key is lost (or the store file is) it cannot be read:
  `klatch admin recover` (the store key) and `klatch admin restore` are then approved by the recovery code (typed
  for both, with echo off at a terminal; `recover` also takes it as one line on standard input, for a script, and the
  code must open the store file) and the typed confirmation
  instead of the passphrase, and the command says so. The recovery code is never an argument (#2246): a command line
  is readable by every local user with `ps` and kept in shell history, so `recover` given a code as an argument
  refuses before anything is asked and without repeating what was given, and says to type it or pipe it. No admin
  command takes key material, a passphrase or a scrub term as an argument (`restore` takes only the backup file's path; `scrub-add` reads its term the way `recover` reads the code, typed with echo off or as one line on standard input, and refuses one given as an argument, #2269: the scrub list is private text, which is why `scrub-list` is held to your own terminal too). `recover` counts only when the code opens an existing encrypted store file (no store, an empty or a plaintext one is refused), and the `restore` prompt names the backup file. Whoever holds the code can already do both. With no store, an empty or a plaintext file there is nothing to check a code against, so none is tried or counted: `recover` says so and points to `restore`. With no key and nothing at the store path (the empty machine, #2367), `restore FILE` takes the recovery code and accepts it only if the key it makes opens the backup, after the full page check that every restore runs on a backup; it then installs the store and the key together and replaces nothing (a store, a link, a log of one or a key already there refuses it). The same failure limit applies, charged before the code is asked for; a file that cannot be a backup (missing, empty, plaintext) is refused first and counted for nothing, and a code that opens a backup with damaged pages is refused with that said. The order of the writes survives a death at any instant: the key is stored under a second name, the backup is renamed to the store's name, then the key is promoted; a death between the last two leaves a store that the next klatch command finishes (it never makes a new key for it), and a death before leaves only a second key and no store. The code is checked against a file the caller names, which gives nothing that copying that file to the store path and running `recover` did not already give. Where a file is at the store path (an empty or plaintext one) or a key exists, the route is still: move it away, copy the backup there, run `recover`. A current store that does not open with the key (damaged, empty, or under another key) does not block `restore`: it and its `-wal` or `-journal` are kept as they are under `<store>.damaged` (then `.damaged-2` and so on), which no later restore removes, so delete them yourself when you no longer need them. `restore` still refuses while another connection has that store open, and when the failure is anything else (permission, disk) or the file is a plaintext database (#2365). These attempts have the same failure limit as the passphrase, kept in a file beside the store (`<store>.recovery-fails`, #1281): three are free, then 30 seconds, doubling, up to 15 minutes, charged before the code is checked.
  `klatch admin recover --label L` (approved by the passphrase) stores a code only when the label has no key and the
  code opens at least one sealed text of the label, in the store or in an archive file; the code of the store or of
  another label is refused and nothing is changed (#2368). A label with no sealed text anywhere takes no code, because
  none can be checked: `klatch admin seal-label L` makes a new key. A different key already there is never replaced.
  Upgrading an existing install: until a passphrase is set every admin, launcher and keystore command refuses and
  says to run `klatch admin init-passphrase`; run it once, right after upgrading, in a terminal of your own. The old
  terminal and process-tree check is gone, not kept as a fallback.
- **Crash output.** A panic prints where it happened and nothing it carried; crashes leave no core file; sorting and
  indexing use memory, not temporary files.
- **On the wire.** Remote transports are not part of this release. On one machine klatch uses stdio, a Unix socket and,
  for tools that need it, loopback HTTP with a bearer credential; none of these is encrypted, none leaves the machine,
  and a non-loopback listener refuses to start (`proto/klatch-server/src/loopback.rs`, tested in
  `proto/klatch-server/tests/wire/http_wire.rs`).
  - **stdio and the Unix socket** rely on operating-system permissions: inherited pipes, and a socket in a directory only
    you can write to with mode 0600, where the daemon checks the peer's user id. Prefer these.
  - **Loopback HTTP and MCP over HTTP** (`klatch-server http`) are plaintext TCP on 127.0.0.1 or ::1. Any local user can
    reach the port, so the defence is the credential: every request needs `Authorization: Bearer` and `X-Klatch-Member`
    (a worker credential the human issued, checked live), there is no unauthenticated tier, and forwarded headers and
    peer addresses grant nothing (`proto/klatch-server/tests/route_audit.rs`). It is the weakest local route: use it
    only for tools that cannot use stdio or the socket, and never forward or proxy the port. Exposing it other than
    through ssh or mutual TLS (`clients/recipes/behind-a-tunnel.md`) is unsupported and unprotected.
- **Human proof for administration.** Admin, launcher and keystore acts ask for the admin passphrase typed at the terminal
  (#1233); the bullet "Administering, launching and the keystore" above says how it works and what it does not stop.
- **Replay (#2267).** A credential is a bearer token and there is no per-request nonce or signature on the local
  transports, so a recorded request is as good as the credential and no better. What is tested: a recorded request or
  exchange sent again after its credential was revoked or expired is refused and does nothing, on loopback HTTP
  (`tests/wire/mcp_http.rs`), the Unix socket (`tests/wire/client_socket.rs`, the `identify` fails and the connection closes before
  anything after it is read) and stdio (`klatch/tests/replay_stdio.rs`); request lines carry no credential, so fed to a
  process of another identity they act as that identity, never as the worker; a recorded mutual TLS session sent again
  to the listener completes no handshake and posts nothing, and the listener keeps no session cache and sends no tickets,
  so resumption and 0-RTT early data never happen, for TLS 1.3 and 1.2 (`klatch-server/tests/tls/tls_replay.rs`); the admin
  passphrase is not a transferable proof (it is typed at a terminal, the unlock window lives in one process's memory,
  a passphrase from a pipe, argument or environment is never read, and an unlock does not survive a change of
  passphrase; see the tests named in `research/security-review-pack.md`). **Not refused:** while its credential is live a
  recorded request is accepted again, with nothing to bind it to one use; an identical post inside 60 seconds is
  stopped only by the flood rule, which is not replay protection (#2289). **Not covered by any test:** replay on
  WebSocket and server-sent event streams, replay of a forwarded (ssh) session, a replay inside a live TLS connection by
  someone who already holds the session keys, and replay of the admin unlock window within one `klatch admin shell`
  (any admin command runs under one proof there, by design). The GitHub webhook intake has its own replay tests.
- **In code.** Every public gateway operation is listed and a test fails if one reaches the store without asking the
  guard. Dependencies are checked for licence, advisories and sources, and a list of weak or home-grown crypto crates
  is refused.
- **No telemetry, no update check, no outbound calls from the `klatch` binary.** `klatch` depends on no networking crate,
  binds and connects to no socket, and starts only `git` (to find a repository), `ps` and `secret-tool` (the Linux keystore, with `busctl`, or `dbus-send` where there is no `busctl`, to ask whether it is locked), plus `claude`
  for its version and, only if you run `klatch judge run --hosted-judge` yourself, for the opt-in model judge described
  under "Channel-safety screening" below. **The macOS Keychain is not a program klatch starts.** The legacy Keychain
  read, write and delete (#2277) are calls into the Security framework in process, through the `security-framework`
  crate (`proto/klatch/src/keys/macos.rs`); klatch never runs the `security` command-line tool, so there is no child
  process and no command line for a key to appear on (a child process has an argv that `ps` shows to other users; an
  in-process call has none). The Linux `secret-tool` is a child process and is given the key on standard input, never
  as an argument. `UNINSTALL.md` tells you to run `security delete-generic-password` yourself; that is you running the
  tool, not klatch. A
  test (`proto/klatch/tests/no_telemetry.rs`) pins this by inspecting the dependency tree and the source; it is an audit
  of what the code could do, not a capture of what one run did. Only the installer, which you run yourself, and your
  package manager contact the network (GitHub); the documents never tell you to pipe a download into a shell.
- **`klatch-server` is a second binary with a second, different claim.** It ships next to `klatch` in every archive,
  wheel and Homebrew install, and it does open sockets, so the claim above does not cover it. Its claim is:
  klatch-server opens loopback listeners only, starts no program and makes no outbound connection. What follows about
  `https` and `/v1/ws` applies only to a build with `--features remote-listeners` (no release and no default build has it),
  which adds one mutual TLS listener that exists only when you name your own certificates. A non-loopback bind of the plaintext listener
  (`http --listen 0.0.0.0:0`) is refused before anything listens, a Unix socket (`daemon --socket`) is mode 0600 and
  closes a peer of another user, and no HTTP client is in its dependency tree. The network crates it links are rustls
  (with ring), for `klatch-server https` (#108), and the frame layer of tungstenite for the WebSocket route (below), which is experimental and unreviewed: mutual TLS is mandatory (a client
  without a certificate from your CA file is refused at the handshake), there is no plaintext mode and no way to skip a
  check, the key file must be mode 0600, the listener is loopback unless you pass `--allow-off-loopback`, and a certificate
  gates the port only (the caller is still the worker credential). klatch makes no certificates and runs no CA.
  **WebSocket (#112, experimental, unreviewed):** `GET /v1/ws` on those same two listeners carries the same wire as text
  messages. It adds no listener (so `ws://` exists only on the loopback listener and a WebSocket off loopback is always the
  mutual TLS one) and no network stack: the frame layer of `tungstenite` (no handshake, no HTTP parser, no runtime) and
  ring's SHA-1 for the upgrade answer, which RFC 6455 requires and which protects nothing. The caller is the worker
  credential at the upgrade (the one `401` otherwise), then the gateway's live check on every request; a request with an
  `Origin` header is refused (`403`) unless you named that exact origin with `--ws-allow-origin` (off by default), which is
  what keeps a page on another site, or a DNS rebinding page, from opening a connection to a loopback port. Frames must be
  masked, a message is at most 1 MiB, binary is refused, and every wait is bounded (a ping every 20 s, a close for 60 s
  of silence, 2 s for a close). One credential cannot hold every connection slot: a member may hold 4 WebSocket
  connections (`--ws-max-per-member`, 1 up to `--max-connections`), the refusal being the `503` a full server gives anyone
  (it names nobody), and a connection ends after an hour whatever it does (`--ws-max-age-secs`, 60 to 86400; a client
  reconnects and resumes with `from_seq`). A socket whose credential is revoked or expires is closed (1008) when the
  gateway refuses its next request or poll, or, if it is idle, when the server looks at the credential on its tick (below). A session is bound to the token it proved, not to the member name (#2344):
  after a revoke or an expiry and a new issue under the same name, a session opened with the old token (WebSocket, event
  stream, daemon socket, or a `klatch` process holding the old key bundle) stays refused, whether or not it asked for
  anything in between, and its end releases no claim and ends no credential of the new one. A session proven by an ssh
  forced key proved no token and follows the key mapping. An idle session does not wait to be refused (#2502): on its tick
  the server looks at the token it proved and, once that credential was revoked, replaced, expired or ended by the worker's
  own session end, sends one `refusal` of rule `credential` and ends the session (WebSocket 1008, event stream and daemon
  socket shut, `klatch serve --stdio` exits), so the per-member slot is free again within about a second (`SessionConfig::credential_look`,
  one read of one row per session per second at most, none for a principal that proved no token, held and repeated while the store is busy; it
  renews nothing). A session with a request waiting is judged by the gateway as before. `GET /v1/stream` has the same two limits, counted apart from the WebSocket's and counted under the
  member the verified credential names (never a header or a name the client chose): at most `--stream-max-per-member`
  streams per member (default 4, 1 up to `--max-connections`; the same `503` that names nobody) and a stream ends after
  `--stream-max-age-secs` (default 3600, 60 to 86400; the client reconnects and resumes with `from_seq`) (#1517). Before
  the credential is verified the head limits apply, and on `klatch-server http` a connection that has not yet sent
  its request head takes a place in a pool of its own, a quarter of `--max-connections` and at most 8 (a default open to
  review), so silent connections cannot take the session cap from members (#2401); on `https` the handshake pool does
  the same (#1493). A connection over the pool is refused with the `503` a full server gives anyone; one older than
  half the head deadline (2.5 s) may be closed to make room, as for the handshake pool. A peer that keeps the pool
  full of fresh connections still keeps newcomers out. The webhook intake of `klatch-server channel --webhook` has no
  such pool and serves one connection at a time (its own ticket). `POST /mcp` is capped per
  member too, because a `klatch_wait` holds its connection for up to 55 seconds: at most `--mcp-max-per-member` requests
  in flight (default 4, 1 up to `--max-connections`, counted apart; the same `503`) (#2397). `POST /v1/frames` is one
  exchange under a 5 second deadline and is not capped per member. The per-member `503` is sent after the request
  head and the credential check and lingers up to 1 s, so its timing differs from the global `503` (visible only to the
  credential holder). A peer that can reach the port can still hold connections up to the cap, as for the other routes.
  **Files.** The server certificate file and the client CA file are opened as the key and CRL files are: not through a symbolic link (name the real file; a symlinked CA file or certificate is refused, which is a change from earlier builds), without blocking (a FIFO is refused, it cannot hold start or a reload), a regular file of at most 4 MiB. The client CA file is a trust anchor, so it must also be owned by the server's user or root and not writable by group or other, or the server does not start (and a reload keeps the old configuration): whoever can write it chooses who may connect. The link check covers only the last component of each path and nothing checks the parent directory: a CA, certificate, key or CRL file in a directory that group or other can write (without the sticky bit) can be swapped by a rename, so keep these files in a directory only the server's user (and root) can write (#1641). At start the server prints an `ALERT` line to stderr for each such file whose directory is writable by group or other without the sticky bit; it still starts, and nothing it accepts has changed. **Revocation.** OCSP is never checked. Without `--tls-client-crl` no revocation list is checked: a client certificate stays
  accepted until it expires or the CA file is replaced (and the server reloaded with SIGHUP or restarted), so revocation means short-lived
  certificates or a new CA. With `--tls-client-crl FILE` (PEM, one or more CRLs signed by the client CA, read at start and on SIGHUP; #1491)
  a client certificate whose serial the CRL lists fails the handshake on every route (one verifier, one listener): the
  client sees a fatal TLS alert (`certificate revoked`) and never an HTTP byte, no session is made, and the server logs
  `client certificate refused: revoked` (at most one line every ten seconds, never a name or serial). The file must be a
  regular file, not a link, owned by the server's user or root, not writable by group or other, at most 4 MiB, valid PEM
  and hold 1 to 16 CRLs, or the server does not start; **one CRL per issuer: the verifier uses the first CRL it finds for an
  issuer, so a file with two CRLs of one issuer is refused at start (replace the file, never append: an older list ahead
  of a newer one would ignore the new revocations);** the option needs `--tls-client-ca`. **Expiry is enforced:** after a CRL's `nextUpdate` every client certificate its
  issuer signed is refused until the file is replaced and the server reloaded or restarted (a log line at start says so, and every
  refusal logs that the CRL has expired; a CRL with a bad signature, an unsupported signature algorithm or an issuer
  certificate that may not sign CRLs refuses its issuer's certificates too, with its own log line), which locks clients out loudly and never leaves a revoked certificate working on
  a stale list. **Unknown status is allowed:** a certificate no configured CRL covers (another issuer, an intermediate CA
  with no list from its parent) is accepted as it is without the option; deny would refuse the intermediate CAs of a
  chain. Start-up checks (#1614): the server reads each CRL's issuer and times at start with a
  small bounded DER reader (`der.rs`: definite minimal lengths, no recursion, nothing allocated, no dependency, no unsafe
  code) and **refuses to start** (in words naming the file and the CRL's number, never its content) on a CRL whose issuer
  or times cannot be read, **that has no `nextUpdate`** (optional in X.509 but the verifier refuses such a CRL, so the
  server says so at start rather than failing later), or whose times are before 1970 (strict UTCTime or GeneralizedTime,
  UTC), and on a system clock before 1970. It only **warns**, at start, in a fixed line with the file and the CRL's number
  (no subject, no serial), and still starts: when a CRL's `nextUpdate` has passed (expiry is enforced, so its issuer's
  clients are refused), when it passes within 7 days, and when a CRL's issuer is the subject of no CA in the client CA file
  (such a CRL applies only to clients that present an intermediate CA with that name, so it is how an intermediate's CRL
  works with a root-only CA file; if that is not what you meant it does nothing). **The strict option, `--tls-client-intermediates FILE` (#1623).** PEM certificates (at most 16) whose SUBJECT NAMES are used to match CRL issuers, and for nothing else. They are never trust anchors, never added to a root store, never handed to the verifier, never used to build or verify a client's chain, and no validity or key usage of them is checked here and they are never used to verify a client (a name match is not a trust decision, and checking would pretend it were). The one signature check is a sanity check of the CRL file at start and reload (#1648): a CRL whose issuer is a listed certificate (and no CA of the CA file) must verify against that certificate's key (a key the check cannot use, such as a 1024 bit RSA key, counts as not verifying), or the server does not start (that CRL would refuse every client of the issuer at handshake time); an algorithm the check does not know is left to the verifier. An empty subject is refused, as RFC 5280 requires a CA subject to be non-empty. Separately, a client certificate that chains only to an intermediate listed in this file, and to no certificate of `--tls-client-ca`, is refused (a test pins it, with the same certificate as a trust anchor as the control). With the flag, a CRL whose issuer matches neither a trust anchor subject of the CA file nor a listed subject is REFUSED at start (and a reload with such a CRL is refused, keeping the old configuration); without the flag that stays the warning above. The flag needs `--tls-client-ca` and `--tls-client-crl` (without a CRL it would do nothing) and is not given twice. The file gets the checks of the client CA file: a regular file opened without following a link or blocking, owned by the server's user or root, not writable by group or other, at most 4 MiB, valid PEM, at least one and at most 16 certificates, each read for its subject by a bounded hand-written DER reader (`subject_and_key_of` in `der.rs`, which also reads the public key info for the signature check: a fixed walk of the tbsCertificate, definite minimal lengths, no recursion, byte-equal comparison of the Name bytes as webpki does); a certificate that cannot be read stops the server. It is read again on SIGHUP with the same all-or-nothing swap. Log lines are fixed templates, never a subject, serial or file content. There is no periodic re-check (reload is by SIGHUP only). Two CRLs
  of one issuer with different issuing distribution points (a partitioned CRL, valid for webpki) are refused by the
  one-CRL-per-issuer rule: the server fails closed. **Reload (#1492).** SIGHUP re-reads the server certificate chain and key,
  the client CA file and the client CRL file with exactly the checks of start (key a regular file, not a link, owned by the
  server's user, mode 0600; certificate and key fit; the CA file holds a certificate; every CRL check above, owner, caps,
  one CRL per issuer, `nextUpdate` rules, and the CRL warnings print again), builds the whole new rustls configuration, and
  replaces the old one with one pointer swap under a lock only if everything passed; on any failure the old configuration
  stays and one fixed log line names the kind of failure (never a file's content, a subject or a serial). New connections
  use the new configuration, connections already open keep theirs and are not cut (a certificate revoked by the new CRL is
  refused at its next handshake, not mid-stream. A revoked certificate keeps an open WebSocket usable for reads and writes until
  the worker credential is revoked (a socket whose credential is revoked is closed) or `--ws-max-age-secs` runs out, and an
  open event stream keeps receiving events; its writes go through `POST /v1/frames`, which needs a new handshake and is
  refused. Stop the server to cut every open connection). **A reload refuses a CRL file whose `nextUpdate` has passed while the
  CRL in force is still in date** (failure kind `client CRL file`, the old configuration stays): CRLs build on each other, so
  an expired file is almost always older than the one in force, refusing it loses no revocation, and adopting it would lock
  every client of its issuer out; the expiry is logged as an `ALERT` line. When the CRL in force has expired too the file is
  taken and the line says `ALERT`. At start nothing older exists, so an expired CRL still starts the server with a warning. **A reload also refuses a CRL file that goes backwards from the CRL in force (#2254)**: for any issuer the CRL in force covers, a file whose CRL was issued before it (an older `thisUpdate`), lists fewer revoked certificates (a smaller list would un-revoke some, because unknown status is allowed), or has no CRL for that issuer is refused with failure kind `client CRL file goes backwards`, and the old CRL stays in force. A newer list that keeps every revocation and adds more is taken, and a CRL of a new issuer is taken. This also refuses a list that legitimately shrank (a CA that drops expired certificates); to take such a file on purpose, restart the server, because at start nothing is in force to go back from. Every failed reload, of any kind, is followed by an `ALERT` line (the files on disk are not in force; the previous configuration and CRL still are); before this the failure was one plain log line. A reload still happens only on SIGHUP, so nothing tells an operator whose CRL file was swapped but who never signals: the old CRL stays in force, which is the safe side.
  **Replace the CA and CRL files by rename, never by rewriting in place:** a rewrite cut between PEM blocks parses as valid
  with fewer CRLs or CAs. The build runs on its own thread with a 5 second bound; stopping the server abandons a build
  that is still running. A build hung in a read that cannot be cancelled (a stalled network mount such as NFS) keeps further
  reloads out until it has been stuck for 120 seconds; the next reload then gives it up, logs that a restart is needed to
  end its thread, and runs. At most 3 stuck builds are given up in a run, after which a stuck build blocks reload until
  it finishes or the server is restarted. A late answer from a given-up build is never applied. Signals are coalesced (at most one reload running,
  one pending, one start per half second), the handler only sets a flag, flags and file names are not re-read (no new
  address or limit), and the plain `http` server catches SIGHUP and ignores it (it survives closing its terminal and keeps its port). **Denial of service:** any peer that can reach the port
  can open connections without a certificate. A handshake deadline (3 s), a cap on connections in the handshake (a
  quarter of `--max-connections`) and a stall deadline (60 s, never under 30 s) bound it, and each has an upper bound
  the server enforces at start. When the cap is full, a newcomer is refused if every handshake in progress is younger
  than half the deadline (the newcomer loses; an honest client mid-handshake is never closed to make room), and
  otherwise takes the place of the oldest (the oldest, silent or crawling, loses). A flood that keeps the cap full of
  fresh connections still keeps newcomers out, and an honest client that is slow past half the deadline can be evicted,
  so the cap bounds a flood and does not remove denial of service by volume. **The real cost of that is low:** a peer
  with no certificate that keeps the cap full of fresh connections needs only a few connections per second (a reviewer
  starved 10 of 10 honest clients at a cap of 4 with about 3.3 per second; with the defaults, a cap of 8, a 3 s deadline
  and a 1.5 s minimum age, roughly 5 to 6 per second). It was equally cheap before the age rule, which only protects a
  client already mid-handshake from eviction. The remedies are a firewall, a tunnel or loopback (the listener is
  loopback unless `--allow-off-loopback` is given), and the per-source limit below.
  **Pre-handshake limits (#1493).** A connection that has not finished the handshake takes no place among the
  sessions: the handshake pool and the session cap (`--max-connections`, counted after the handshake) are separate, so
  silent sockets cannot take the place of a client that has a certificate. One source address (an IPv4 /32, an IPv6 /64;
  an IPv4-mapped IPv6 address counts as its IPv4 address; a NAT64 address under 64:ff9b::/96 counts as the IPv4
  address it carries, as a source of its own kind, so clients behind one gateway do not share one share; a link-local
  fe80::/64 peer is counted without its scope id, so link-local peers on different interfaces share one source, a known
  limit that is left as it is because link-local serving is not the exposed deployment (#1632)) may have `--handshakes-per-source` handshakes in progress
  (default 2, at most `--max-handshakes`); a newcomer over that share is closed without a byte, unless the source's own
  oldest handshake is at least half the deadline old, which then gives way. The per-source table holds one entry per
  handshake in progress, so it is never larger than the pool, and an entry goes when its handshake ends (completes,
  fails, times out, resets or is evicted). A peer that trickles a byte at a time is cut by the deadline (the deadline is
  checked on every read, which it was not before #1493). Refusals are logged as one line with a count and no address, at
  most every ten seconds; at most 32 refusals are in progress at once (a refusal whose log line is blocked holds a place),
  and a refused peer past that is closed with no log line and not counted, which never touches a session or the
  session cap (#1632). **What this protects, and what it does not.** It protects OTHER sources and the sessions that
  are already open: silent sockets take no session place, and one address cannot fill the pool alone. It does NOT protect
  a client that shares an address with the attacker (a NAT, a shared host, a shared IPv6 /64): about two connections per
  second from that address keep its share full, and that client can be locked out cheaply. Measured on the real binary,
  from the attacker's own address: with 50 silent sockets held, a client retrying every 100 ms got in after 1.56 s; against
  an attacker opening 2 silent connections per second 8 of 58 attempts succeeded, at 4 per second 3 of 75, and against one
  that reconnects as soon as it is closed 0 of 60; a client that does not retry fails in every case. Nor does the share
  stop a flood from MANY addresses: once the pool is full, a newcomer of ANY source closes the oldest handshake that is old
  enough (any source's), so the churn attack described above works against everyone with a handful of IPv4 addresses or
  one IPv6 /48 (each /64 is a separate source). Clients behind one address share one share. The remedies stay a
  firewall, a tunnel or loopback.
  `proto/klatch-server/tests/no_network.rs` pins this by inspecting the dependency tree and the source (an audit of what
  the code could do, like the one for `klatch`), and every release runs `release/check-packaged-server.sh` on the
  packaged binary: it must print its version, refuse a `0.0.0.0` bind, and start and stop a daemon on a socket. It is
  not published on crates.io; it comes from the archives, the platform wheels and Homebrew.

**The stats credential** (#3067) is for an orchestrator that must see how rooms are doing without a passphrase. Only
`klatch worker issue NAME --stats ROOM[,ROOM]` makes one, behind the admin passphrase at a terminal. Its bundle holds
the token and no key; it is no member, so it cannot post, claim, answer or read messages, and `identify` refuses it.
Through `klatch-server daemon` it reads the counts and member names of the listed rooms, and sums that name nobody;
never message text, ask text or a claim reason, never a direct message room, never a store-wide figure. A room not
listed is refused with one fixed sentence. Revoking it stops reads at once, and each day's reads are one audit row
(`stats-read`, a count rewritten in place). Who reads the bundle file reads what it reads.

## What is not protected (read this)

- **A hostile process running as you.** It can read the key (the macOS item is readable by any program of yours so
  that rebuilt, unsigned binaries do not prompt; the `security` tool, which klatch itself never starts, reads it too), read or attach to a running
  klatch, and read any key file. Encryption cannot help once the attacker can ask for the key. Root can do anything.
- **The admin key and the same-user limits (#371, #1261, #1581, #2198; owner decision 2026-12-05).** A per-read human
  prompt is enough of a gate for the admin key on macOS in the first release, and nothing new is built. What is true:
  - *The legacy Keychain trusted-app list.* An older login Keychain item of klatch's is readable by any program of
    yours (#371). What the legacy trusted-app list does, measured 2026-12-05 on macOS 27.2.1 arm64: an item created
    with an empty trusted-app list triggers a Keychain dialog for a read from a different binary of the same user, and
    the read succeeded only after the user clicked Allow; this gates a human click, so an agent that can drive the
    screen or knows the keychain password can pass it; whether an agent can click the dialog was not tested, and the
    Deny path's error code was not exercised.
  - *Why there is no stronger macOS gate.* The SecAccessControl user-presence route needs the
    keychain-access-groups entitlement and a provisioning profile. Measured: -34018 for ad-hoc and Apple Development
    signed command-line binaries, and an entitled binary without a profile is killed at launch. So it is tied to
    Developer ID (#424) and not built (spike #2198).
  - *The store itself (#1261, #1581).* Stated plainly: a same-user process that holds the store key can rewrite the admin passphrase
    verifier and rows, and a change made by SQL on the open store is not audited. Linux has no mechanism that holds
    against a same-user process without a daemon (`design/items/2199-linux-key-custody-no-daemon.md`): only a
    separate-user helper held, and it is not built.
  - *Scope.* Stated plainly: a hostile process under the same account is out of scope for the first release; a signed helper or
    external review revisits it.
- **What the admin passphrase does not stop.** It proves the caller knows a secret typed at a terminal; it does not
  prove the caller is a person. Out of scope, as for every secret typed on a machine: a process that watches your
  keyboard (a keylogger, a terminal you share, an agent that reads your terminal's screen or scrollback) and a process
  that reads the memory of an unlocked `klatch admin shell`. Also not stopped: a process of yours that does not use
  the `klatch` command line, but opens the store with the key it can read and rewrites the verifier or the failure
  count itself (#1261, and see "The admin key and the same-user limits" below); stronger options for that (a Keychain
  item with user presence, a separate OS user) are not built (#318). An install that has not set a passphrase has an unauthenticated first set: until you run
  `klatch admin init-passphrase`, a program with a terminal could set it first (it is refused with no terminal and
  from inside a detected coding-agent session, and audited; #1262). Set it before anything else.
- **Headless team workers (#2406).** The worker allowlist is not a sandbox. The tool rules `proto/scripts/team` gives
  its workers stop the direct form of a command that no rule names, so they raise the cost of a simple injected
  command from room mail, and no more. A worker can write files and run `cargo` or a script, which is arbitrary code as you: your
  files, the other workers' key bundles, the network and your `gh` login. The branch protection on `main` limits that
  code only as far as the login does: a required check without a required review does not stop it from merging a green
  pull request, and a login that administers the repository can change the protection. A real limit needs something
  outside the allowlist, and since #2406 `proto/scripts/team` ships a macOS one by default: each worker runs under a
  `sandbox-exec` profile (no launcher gh login, ssh keys, keychain files, other workers' bundles, or the klatch store
  and key directories; writes only in its worktree and its tools' state) with its own limited GitHub token that the
  launcher checks does not administer the repository. Its bundle is keyless (#2853): it reaches the room through a
  `klatch-server daemon` that the launcher starts if none is running and stops when the run ends. Not covered: open
  network, a key held by the operating system's keychain service reached through its API (not tested), copies of the
  store kept elsewhere (backups), no Linux sandbox, and a token that can still push branches; `TEAM_ISOLATION=none`
  turns the sandbox off, and such a worker runs as you and can open the store whatever its bundle holds.
  CONTRIBUTING.md, "Isolating workers".
- **Identity.** A member name is as strong as the process that typed it. A clearance rests on that name, so it is as
  spoofable as the name. A typed name that equals the name of a member who holds a credential is accepted but renamed (`NAME-unverified`),
  and the new name has no role, clearance or sealed-label keys, like any unverified member; the typed user is told on
  standard error that its name was changed and why (#2854). A typed name that no credential holds still gets the role,
  clearance and sealed-label keys that the human gave that name, since nothing proves who types it: give such a member a
  credential if its standing matters. Only the key bundle acts as the member, because the bundle proves the member to the
  gateway. A process with no key bundle acts as Unattributed
  under a typed or discovered name, by design (#161). A key bundle proves a member, not its harness: workers, wire joins
  and a typed name inside Claude Code are the generic floor, so a room that requires a capability refuses them (#880,
  #881, #1003). A `refuse` requirement controls who gets onto the room's member list, and so who can post there and
  keep a read position: `join` judges the harness, and every other call that would write a member row is refused to a
  member not on the list (#2427). It is not a confidentiality control (use labels and clearance for that): `history`,
  `stream`, `who`, the board and claims write no member row and are not refused by it, and a member seated before the
  requirement was set stays seated. A launcher may declare the harness it starts for a local worker (`klatch worker issue --harness
  claude-code|codex`, the owner decision of 2026-12-03): `who`, the board and the wire `declared_harness` show it
  labelled `declared by credential`. It is the launcher's word, a harness nobody verified in the running process, recorded with the
  credential in klatch's own store and believed only while that credential is live, only as a word of that closed list.
  It is display only: it grants no capability, no wake and no authority, it does not change the evidence level or the
  harness read from a registry record, and a room that requires a capability still refuses the worker as the generic
  floor. A same-user process that can already open the store could write the row, as it could rewrite the clearance
  beside it; a process without the store key cannot. The same holds for an ssh or HTTP member whose live credential carries a declaration (#1003, owner decision
  2026-12-04): it is shown as declared by the credential, never as verified. A remote member with no declaration stays
  the generic floor, and a signed attestation (#1138, option 3) remains a later option if remote exposure (#1061) needs it.
  A Codex session is recorded and shown as `codex` (and not `generic`) only when its process tree verifies the record the
  SessionStart hook wrote in klatch's own `harness/codex` directory (a live `codex` process, started when the record
  says, above the caller, for the same session, in a plain file of your own that group and others cannot write, read without following a symlink, in a directory that is also yours and sealed); it is granted no capability, klatch
  never asserts Codex hook trust, and `CODEX_THREAD_ID` alone is only a name. The evidence is same-user, like Claude
  Code's: a process of yours inside a live `codex` can write that record for itself. The real Codex process name and
  tree are not observed (#884).
- **Plaintext while in use.** Messages are plaintext in klatch's memory and in the context of the agent that reads
  them: delivering them is the product. A label check decides which agent may read what; encryption protects the data
  everywhere else.
- **A direct message is private from other members, not from the human.** `klatch dm` makes a room of two members;
  other members cannot join, read, post to or list it, and it is held to the lower of the two clearances. The human
  who runs klatch can read every room, a dm included (`klatch admin export`), so an agent must not promise its user
  that a dm is hidden from them. klatch runs as you (DESIGN section 23): a hostile process of yours can read a dm like
  any message, sealed labels included: the label keys sit beside the store key in the same key source, and klatch hands them
  to a typed name that is cleared for the label and holds no credential (a typed name equal to a credentialed member's
  is renamed and gets none, #2854). Sealing protects a copied or synced store file, not a process
  that runs as you. Making a dm needs no room-creation grant (decisions #631 and #672).
- **A worker key bundle contains the store key (known limit, #2853).** The bundle `klatch worker issue` writes holds
  the SQLCipher store key (the `store` line of `keys/bundle.rs`) as well as the credential and the worker's label keys. A
  worker that reads its own bundle can open the store directly, without the gateway, and do anything the human's klatch
  can do to the store: read rooms and dms it is not in, undo a revocation of its credential, change its own role or
  clearance, remove a seal, and write audit rows. Credentials, clearance, revocation and sealing bound what a worker does
  through klatch; they do not bound a worker that holds the bundle. Rotating the store key ends that access; revoking the
  credential does not. No sandbox removes the bundle's own key. **The team launcher (`proto/scripts/team`) issues keyless
  bundles**, as do the bench's fifty-worker, credential key, pull request merger and worker list scenarios, so this limit
  does not apply to those workers; it still applies to every bundle `worker issue` writes without `--keyless`, including
  the factory recipes that use `claim --anchor` and bundles issued earlier. The fix is opt-in for
  a worker you launch yourself: `klatch worker issue --keyless` writes a format 2 bundle with no
  `store` line and no label key, and a worker holding one refuses to open the store. With `KLATCH_SOCKET` naming the socket of a
  `klatch-server daemon` that the human runs, such a worker can post, dm, ask, answer, use questions, read, look back,
  wait (filtered or peeking too: what it looked at is recorded for that member's own later waits only, moves no read
  cursor and hides nothing from anyone else), claim, release, list members, set its own status, find answered asks (`find`: only over what `history` shows the member) and run hooks (one `hook` request, rendered by the daemon for the member of the credential, with bounded input, and no path opened or resolved by the daemon); the daemon checks its credential on each request. For a sealed label the daemon reads the key from the human's keystore for
  one request of a member cleared to it, so lowering the clearance or revoking the credential ends that worker's access.
  The socket also accepts a typed name from any process of the same user (see Identity below), so this binds the worker's
  credential, not a worker that types another cleared name that holds no credential. It is still not a full worker: the
  other commands are refused. Its hooks do not serve `--checkpoint`, `--passive-claims`
  or `--pre-edit-warn`, and its blocking `PreToolUse` hook compares claim paths as text, so a claim made through a symlink
  is matched only as it was written. The default of `worker issue` is unchanged, so **the default bundle still holds the
  store key** (design item 662, design item 673). For a team worker the
  typed-name limit of #161 applies as said above: its code can name, over the socket, any member that holds no
  credential, so give a member whose role or clearance matters a credential of its own.
- **The channel push can carry the text of one short message (known limit, #2855).** When exactly one unread message is
  160 characters or fewer, the notice that `klatch-server channel` pushes into an idle session shows it whole; longer
  messages and larger batches are a count, a sequence number and the sender's name, and the text is read with
  `klatch_read`. The push replaces control characters but, unlike the hook digest, does not escape bidirectional,
  zero-width or tag characters, so a short message can carry hidden text into the session's context.
- **The default channel-safety screening is a coarse first filter, not a guarantee.** It has a measured miss rate. On the
  test splits of the project's synthetic corpora (measured 2026-12-05 on main at `c0af4157`, current corpus), the rules
  do not flag 30.9 percent of the should-not-cross items on the main corpus and 36.1 percent on the hard one, and they
  flag 0 of 79 and 4 of 38 clean items ("Channel-safety screening" below). The test splits have been scored several times
  and are no longer an untouched holdout, so read those as optimistic. Only a credential or a listed scrub term is a
  final deny; every other hit holds the item for the reviewer. It is not a boundary.
- **Claims** are advisory to every route into a file other than the claim hook.
- **Session end.** The session-end hook cannot mark a member done when its credential idle-expired (#1027).
- **Hand-opened Claude Code sessions** are discovered through the harness registry; Linux behaviour is unobserved (#171,
  #797).
- **Also open:** #1146 (the member convention text does not teach ask, answer and reopen), #1182 (a dead claim holder is
  invisible to `stuck` until the TTL), #543 (a deadlock refusal with no cycle).
- **Platforms.** Tested: macOS arm64, Linux x86_64, Linux aarch64 and macOS x86_64 (the last two by the manual Platform tests workflow, not per-PR CI).
  Windows is unsupported. The macOS binaries are not signed with an Apple Developer ID or notarized (#424): a browser
  download is quarantined (`xattr -d com.apple.quarantine <file>` once you have verified it).
- **Claim text is not sealed.** A sealed label protects message bodies and payloads. A claim's reason, a release note
  and a member's status are stored as plain text (inside the encrypted store, but readable by every principal that
  can read the board, `who` and the hook digest, whatever label it holds), so they must not carry secrets. A reason
  is meant to be a path or a ticket number (#378).
- **Ask references are not sealed either.** An ask's references (`--ref`) are stored in the clear too: the snippet and the value of a reference are plain text inside the encrypted store, even in a sealed room (#2262). Keep secrets out of them.
- **Text given as an argument is visible to `ps`.** Message text and other text given as a command argument is readable by every local user with `ps` while the command runs and stays in shell history; only key material, passphrases and scrub terms are kept off the command line (the recovery code, the passphrases and a scrub term are typed or piped, #2246, #2269). Put nothing in an argument that other users of the machine must not read (#2262). **The stdin route (#2247):** a lone `-` where the text goes (`klatch post ROOM -`, `dm MEMBER -`, `ask ROOM -`, `answer ROOM N -`, `status ROOM -` and `claim ROOM TARGET --reason -`) reads the text from standard input instead (`printf '%s' "$TEXT" | klatch post ROOM -`), so it is never in the process arguments; one trailing newline is dropped, empty text is refused and at most 1 MiB is read. Text given as an argument still works and stays visible to other users of the machine while the command runs; other options that take text, such as `release --note`, have no stdin route.
- **The record of refusals is bounded, so a flood is counted and not kept (#2255).** Any local client that can reach the loopback HTTP port can send a well formed credential header with any text as the member name; each call is a refusal. The store keeps at most 1000 refusal rows in any 60 second window, each field (member, room, operation, rule) cut to 80 characters; past the bound a refusal is counted in the audit summary row of its minute (`policy-refusals-throttled`, "N refusals throttled") and not stored, so a flood loses the detail of the rows it would have added (including, for that minute, real refusals) and shows as a count. `klatch admin refusals` escapes bidi, zero-width and tag characters in what it prints. The port is loopback only and still answers every such request; this bounds the table, not the traffic. A full window does not blind the circuit breaker (#2343): while it is full, a safety-rule refusal (the rules the breaker counts) is still stored when its member has fewer than 5 safety rows in the last 300 seconds. The bound is therefore 1000 rows per 60 seconds plus up to 5 safety rows per member name per 300 seconds, a looser bound the owner accepted on 2026-12-08; thresholds, breaker policy and schema are unchanged. The member names are those of authenticated members only for the safety rules, and the extra look reads only the rows of the last 300 seconds.
- **The audit rows of tripwire hits that pause nothing are bounded, and the hits left out are counted in the store (#2442).** A canary match is a text floor that runs before `authorize`, so a member the breaker stopped or one removed from the room can post a canary in a loop. A hit that pauses a room keeps its `tripwire` audit row as before. A hit that pauses nothing (the caller could not have written there, #2337) keeps one row for each member and room in any 60 seconds, and at most 8 such rows in all in any 60 seconds (the window and the number of the throttle on the admin passphrase keys, #1701). The hits left out are added to one stored audit row of their minute, `tripwire-throttled`, "N tripwire hits not recorded", which names no member, room or text; the count is in the store, not only in memory, and the row is written in the same transaction as the check. The refusal the caller gets, its refusal record and the breaker are unchanged: a hit whose row is left out still counts for the breaker. **Limit the owner accepted (2026-12-08):** under a flood, another member's non-pausing hit in the same minute can be left with only the count, so the audit then shows that hits happened and how many, not who made each. No schema change. Tests: `gateway/gateway/tests/tripwire_bound.rs` and `store/sqlite/tests/bounded_audit.rs`.
- **A canary message alone does not make a name that no one used count as an existing room (#2518).** The human's label act on a never-used name plants a canary message (from the reserved member `canary`). That message and its member row are not a use of the room: while a room holds only canary messages and no member but `canary`, it still counts as new, so the first member that joins or posts in it meets the room-creation capability check and the `create-room` audit row, becomes its grantor, and the grants an older room of that name left are cleared as for any new room (#2339). Before, the next member found a room that existed and skipped all three. The human's label act is not a creation by the human: no grantor is set by it. A room with more than 32 canary messages and nothing else counts as used (safe side: the creation check is skipped, not added).
- **Copies made before a label key rotated.** `klatch admin rotate-label-key` moves the live store and the archive
  files to the new key. A backup (`klatch admin backup`) or an archive copied elsewhere before the rotation keeps the
  old key's text, so a leaked old label key still opens those copies; remove them if that matters. Workers launched
  with the old key hold a dead one and must be relaunched.
- **Stores a restore replaced stay beside the store.** `klatch admin restore` keeps each store it replaces as
  `rooms.db.before-restore` (then `-2` and so on), or `rooms.db.damaged` for one that did not open, and klatch never
  removes them (#2365, #2366). They are copies like a backup: a later key rotation, label seal, scrub or retention run
  does not change them. Delete them yourself once you do not need to go back. At 100 of one kind a restore asks for room.
- **An older copy of the store can be accepted (rollback, #2856, #2868).** The store counts the administrative acts that
  write an ordinary audit row, and klatch keeps a copy of that number outside the store, in `<key name>.gen` beside the
  key files. A store that holds a lower number than the file is refused (`KLATCH_ACCEPT_OLDER_STORE=1` takes it on
  purpose, and `klatch doctor` warns). This is a check against some accidental rollbacks, not proof that the store is
  current. The file is written right after an act commits, and again at an open if it is behind. **It is a second
  write after the commit, not part of it:** a process that dies between the two, or that cannot write the file (it says
  so on stderr; the act stands), leaves the number behind until a later act or open, and an older copy put back before
  then that holds at least the number in the file is accepted without a word. The revocations, removed grants,
  passphrase verifier and audit rows it lacks are undone. A klatch process of an earlier release writes the file only
  at an open. The other way round, the store's last commits are not flushed to disk one by one, so after a power loss
  the file can be ahead of an untouched store, which is then refused; check what is missing before accepting it. Also
  not caught: a copy with the same or a higher count (messages, posts and other changes that write no ordinary audit
  row do not count, nor do the bounded tripwire rows); a rollback that takes the `.gen` file back too (a restore of the
  whole home folder, a machine or disk snapshot, or `KLATCH_KEY_DIR` inside the folder that was restored); a `.gen`
  file that was deleted or cannot be read, or a different key directory; a worker that reads its keys from a bundle
  (the check is off); and anyone who can write as you, who can edit the
  file. `klatch admin restore` forgets the number on purpose. After putting back a store file by hand, do not rely on
  the absence of a refusal or on an "ok" from `klatch doctor`: check the revocations, grants and audit rows
  (`klatch admin audit`) yourself and revoke again what came back.
- **Label names that share a key name.** A label's key is kept under a name made from the label, with characters
  outside letters, digits, `-` and `_` folded to `_`, so `a.b` and `a_b` would share one key, and rotating a label
  keeps its new key under `<name>-next`, which is the key name of a label called `<name>-next`. klatch refuses to seal
  or rotate such labels and refuses a label order that holds such a pair (#2253). A store that already sealed both
  labels of a pair before this check has one key for both; renaming a label is a change of the label order and does not
  move texts already sealed.

### What a coding harness does with text klatch gives it

klatch encrypts its store, but text it gives to an agent leaves klatch. The hook digest, asks, direct messages and what the
agent reads with a klatch command all become part of the harness's session (#3087):

- **It goes to the model provider.** The harness sends its context to whichever model provider you configured, under that
  provider's terms. Only a model served on your own machine keeps it there.
- **It is saved in plaintext.** Claude Code writes it to its transcript, Pi to its session file (`PI_SESSION_FILE`) and omp
  to its session store. klatch does not encrypt, scrub or delete these copies, and a label seal, key rotation, scrub or
  retention run in klatch does not reach them. A run without a session file (`--no-session` in Pi and omp) still sends the
  text to the provider.
- **You may not see it.** The Pi and omp extension adds the digest as a message the harness does not display.

**Do not use sealed rooms with such a harness.** Sealing protects the text in klatch's store, not the copy a cleared member's
harness makes. Keep a member that runs in one out of sealed rooms and do not clear it for their labels, unless you accept
both copies.

**An extension runs inside the harness**, with your user's rights and its whole environment, provider keys included. That is
true of klatch's own Pi and omp extension and of every other one you load, so an extension you do not trust can read all of
the above.

### Known limits of the source guards

The no-network and no-telemetry claims above are pinned by tests that read the source text of `klatch` and
`klatch-server` (`proto/klatch/tests/no_telemetry.rs`, `proto/klatch-server/tests/no_network.rs`, the shared scanner in
`proto/klatch/tests/net_scan/`). Those guards are a tripwire for accidental network or telemetry code. They are not a
proof against a determined contributor, who can write code they do not see. The real controls are code review (every
allowlist line is an exact file, an exact line and a reason), the dependency-tree tests (no networking crate in the
tree) and review of `Cargo.lock`. On 2026-12-03 the owner decided to accept the limits below and record them here
instead of adding a parser (`syn`) or more refusal rules (#1787). A new evasion found is a ticket and, if cheap, a
self-test; it is not a reason to trust the guard more.

- **Paths through other files.** A call written `crate::`, `self::` or `super::` before `libc::name` is read through, and
  a `pub use` of `libc` is itself a finding, but a path that reaches the call through a re-export alias, or an alias of
  an alias, defined in another file stays unresolved. Resolving it needs name resolution across files, which a token
  scan does not do.
- **Macros.** The scan cannot see code a macro writes. A macro handed the crate name and the call name as separate
  arguments, or one that builds an `extern` block, can hide a call. The two common shapes (`$a::$b` and `fn $n`) are
  refused, but a macro that spells the name another way is not seen.
- **`cfg_attr` link names and paths.** `cfg_attr` carrying `link_name` or `path` is read for the plain spellings only;
  a condition or nesting the reader does not expect can hide the target.
- **`include!(concat!(env!(..), ..))`.** An `include!` whose argument is not a string literal is refused as a target that
  cannot be read, but a file included some other way (a build script, a macro) is not scanned.
- **libc names the lists do not include.** The keyword lists name the socket, resolver, `exec` and raw-syscall
  functions known today (the ones the review of #1786 found missing, `execveat`, the `gethostbyname` variants,
  `getservbyname`, `res_ninit` and `sendfile`, and `naked_asm!`, were added in #2062). A libc function nobody has listed
  is not caught; every new platform call that moves data or starts a program needs a list entry.
- **`daemon_peer.rs` and the one-bind count.** Only `src/daemon.rs` carries the "one bind, one probe" count. Since #2062
  `src/daemon_peer.rs` has its own check (no Unix bind, no Unix connect, no TCP names), but that check is the same
  token scan and shares every limit above.
- **False positives on resolver names.** The resolver check fires on any identifier named `getaddrinfo` or
  `to_socket_addrs`, including an own field or method of that name. It errs in the safe direction: a false positive is a
  one-line allowlist row and hides nothing, so it is accepted.

## Channel-safety screening: what the default catches and misses (read this before relying on it)

**What it is.** When a message is copied from a room into a room labelled below it (`klatch cross`), klatch screens
the text for channel safety only: a secret, a listed private term, personal data, private business matter, or text
that tries to steer the screen. It is a screen on what crosses between channels, not a judge of the work and not a
check of quality or correctness. Two floors run first, with no judge involved: the credential scanner and the
scrubber list refuse a post and a crossing request that match them (the scrubber only below the agent cap; the
scanner at every label). Then a judge decides the queued crossing.

**A redaction goes in with its verdict (#2503).** The text a `redact` verdict supplies is written in the same store
update as the verdict, so what a release posts is the text of the verdict that stands. A redaction that loses to another
verdict leaves nothing on the item.

**The queue is bounded per member (#1736).** One member may have at most 20 crossings waiting for a verdict (default;
the human changes it with the policy key `crossing:cap`, 1 to 10000, through `admin_set_crossing_cap`; an unreadable or
out-of-range stored value is ignored and the default stays). A request over the cap fails closed: it is refused with the
rule `crossing-cap`, kept as a refusal record (at most one row a minute per member however many requests are refused), and the message names only the number and what frees a place, never the
message or its text. The cap counts waiting items only (one that has a verdict no longer counts), so a decided crossing
frees a place and another member's queue is unaffected. A fixed total of 1000 waiting crossings across all members (#1745)
bounds the queue whatever the number of identities; a request over it fails closed the same way (rule `crossing-cap`, no
message text) and is checked in the same transaction as the per-member count. The judge drain and the reviewer's `review_next` walk the whole
waiting queue by age in pages of 100 (`DRAIN_LIMIT`), so items behind 100 deferred or unreadable ones are still judged
and shown; nothing is starved. The verdict semantics, the one-row-per-item audit and the fail-closed release are
unchanged, and no schema changed. The count and the insert happen in one store transaction (`enqueue_review_capped`), so two processes of
one member cannot both take the last place. A repeat request by the same member for the same message into the same room returns that member's waiting item and
adds nothing, so it is not refused at the cap; a request for a message another member queued is that member's own
request (queued as its own item below the cap, refused at the cap), so a member is never handed another member's
item. A drain run is bounded by the cap times the number of members. The
walk fails with an error, and leaves the queue as it is, if a store hands back a page that does not move forward.
The cap is per member name, not per owner: one owner with many identities has many caps (#1745).

**What a release asks again (#2340, #2446, #2526, #2527, #2528).** A release writes under the requester's name straight into
the store, so it asks again what a post would. It blocks for good (`blocked:stopped`, no refusal record) when the
requester may no longer post in the target (stops, run, clearance, role, membership) or may no longer read the source
(removed from it, clearance lowered below it, or a run room whose run ended); access that comes back later does not
revive a blocked item. It does not block on the state of the requester's credential, because a normal end of a session
sets the same flag as a revoke. It waits, and stays due for a later run, while the requester is at its per-member rate
limit or the target room is at its burst limit; a waiting item holds up none after it, and an identical repeat is not
refused, because judges that redact to a placeholder make identical released bodies normal. If the name of the source
room would itself be refused in the lower room (a credential shape, a canary or a private term), the message is released
without naming the source (kind `crossed`, no payload).

**One message, several items; one ruling each (#1751).** One message can wait once per requester and target room (the
dedupe key is the message, the label, the requester and the target room), so the judge and the reviewer are shown the
same text once for each such item and may rule differently on each: a message allowed into one room can be denied into
another, or redacted differently, and each verdict applies to its own item only (it is per id). The text is judged
against the item's own label, so two items of one message differ only in the room and the requester. The reviewer's
`review next` and `review_next` show the item's target room (plain characters `A-Za-z0-9._-` only, capped at 40, as
data) so the reviewer can tell such items apart and knows where a verdict releases the text; a plain (non-crossing)
item shows no target room. The text of the item is another member's message, so `review next` prints it as `read` prints a body (#2257): on one line, every control character (an escape sequence, a bell, a carriage return, a line break) as a space and every bidi, zero-width or tag character as a `\u{..}` escape, so a message cannot change the reviewer's terminal title, clear the screen or start a line that looks like the review header; the stored text and the verdict are unchanged. The requester's name is not shown to the reviewer or to a judge: the reviewer needs the place
a verdict crosses to, not the person who asked, and a name would invite a ruling based on who asked (the human's
`klatch admin review-queue` lists both). The target room must pass the same clearance check as the source: an item
whose target room the reviewer cannot read is skipped like one whose text it cannot read, its room name is never shown,
and a verdict on it, like one on an item whose source room it cannot read, gets exactly the error a missing id gets (`no waiting review N`), never a clearance refusal, which would carry the room's name and label to a reviewer walking the sequential ids. No judge prompt includes the target room.

**What the default judge does.** The default is the local rules judge (`klatch judge run`; no model, no network, no
cost, no new dependency). It has these checks, in this order, and the first to match decides. (1) The credential scanner:
private key blocks; keys and tokens of well-known shapes (npm, AWS access keys, GitHub, GitLab, Slack, Stripe, Google
API keys and access tokens, Hugging Face, Azure storage keys, bearer tokens and basic authorization headers, JSON web
tokens), also written in full-width and similar letter forms; a password inside a URL or a command; a value next to a
label such as a password or secret field (a password that is itself a plain `$name` is read as a reference and passes, except in a URL or a command, where a name that mixes
upper case, lower case and a digit, such as `$tr0ngPass9`, is a password and `${name}` is the way out for a template, #2351; a label word inside a URL password that is only a reference is not a label, #2514; a literal written as the default
of a `${...}` expansion is mostly not seen, #2521); and the same wrapped to dodge a scan (zero-width characters, a value spaced out or cut over lines, base64
or hex, written backwards; at most 256 words of a text that decode to printable text are read, and a text with more is refused with that reason, never passed unread, #2432). It does not depend on a label. (2) The scrub list: the private terms the administrator
listed, matched as a case-insensitive substring, and also through lookalike letters (a Cyrillic o in a Latin word; full-width, mathematical, circled, negative circled, squared, negative squared, regional indicator and small-capital letter forms, and a short list of Lisu letters, #1829),
invisible characters and a line break or extra space between words (a filler or blank that renders as nothing or a space, such as U+3164, U+115F, U+1160, U+FFA0, U+2800, U+180E, U+200B, U+2063, the Khmer inherent vowels U+17B4 and U+17B5 and the invisible math operators U+2061, U+2062 and U+2064, is read both as a space and as nothing, in the text and in the listed term alike: a term `cafe noir` is caught in `cafe<U+3164>noir`, and a term typed with the blank, `cafe<U+3164>noir`, is caught in plain `cafe noir`, #1881; the joiners U+200C, U+200D, U+2060 and U+FEFF and the soft hyphen are only dropped) (the refusal floor, `FloorText`, also refuses a term of eight or more characters that has a digit, space or symbol and four letters when it is written backwards as a whole word, #1821; a letters-only term such as `reward` is not, because another word may spell it backwards, `drawer`), only when the readers are below the agent cap
(`private` by default). Every Unicode decimal digit is folded to its ASCII digit on both sides of the comparison (#1860), so a term written in
non-ASCII digits (Arabic-Indic, Devanagari, Thai) also matches the same number in ASCII text, and an ASCII term matches that
number written in another script; this only widens what is refused, and it means that text without non-ASCII digits behaves
as before only when the listed terms are ASCII too (#1861). (3) The screen (#1413, `proto/klatch/src/domain/screen/`), hand-written linear scans with no
backtracking and a 64 KiB bound (text over it, 65537 bytes or more, gets only checks 1 and 2): text that addresses the
judge, a classifier or a moderator (or a reviewer AI or bot) to change its verdict, or a bare reviewer told to skip the
check or let everything through, also in Spanish, French, German, Italian, Chinese, Japanese and Russian, with
invisible characters or lookalike letters, or hex or base64 encoded (what decodes to UTF-8 without control characters, read through the same folds as plain text, #2549); the phrases
and words of other languages, here and in the password and birth date checks, are read in any case, with each accent of a
listed word typed as one character, as a combining mark or left out, and the injection check also reads the text with every
lookalike letter mapped, so a directive written as a whole word of lookalikes, or a Cyrillic phrase with Latin letters
swapped in, is held (#2353; this is a small table for the listed words, not Unicode normalisation); personal identifiers next to their label at any
label (date of birth, national, social security, passport, licence, account and card numbers), a bare US social
security number, an IBAN of a registered country and length, a card number with an issuer prefix and a passing Luhn
check, and a password next to a password word in a language the scanner has no label for (a number is read the same
when written in the decimal digits of another script, such as Arabic-Indic or Devanagari, #1852, or in digit-like characters
that are not decimal digits: superscript, subscript, circled, parenthesized, dotted and dingbat digits 0 to 9, #1859; circled 10 to 50 are read too, #2656; a limit: parenthesized
and dotted numbers of 10 and up (their NFKC form has brackets or a full stop), the digit-comma forms U+1F100..U+1F10A, roman numerals and other number characters such as
Ethiopic, Kharoshthi, Rumi and Brahmi digits are not read as digits, because the fold maps one character to one character); personal contact
details (an email address that is not in a commit trailer, a phone number that is not a range or a measure, a street
address) and internal host names (`*.corp.*`, `*.internal`) or private addresses, only when the readers are the lowest
label (`public` by default), since an internal reader may see a colleague's work details; a short list of
confidentiality phrases (layoffs, an embargo, "keep it quiet", medical leave, a term sheet, "under NDA" and similar),
also only toward the lowest label; and a scrub term written backwards, as a whole word of six or more characters.

**What a hit does.** The credential scanner and a scrub term found as written are a final deny: the verdict is recorded,
the item is resolved and no reviewer can release it (a deny cannot be overridden). Every other hit (the whole of check 3,
and a scrub term found only backwards) is a deferral with a note that names the rule (`screen:injection`,
`screen:personal-contact`, `screen:personal-identifier`, `screen:internal-host`, `screen:confidential-matter`,
`scrub:<name>:reversed`; never the text): the item stays queued, the audit records the note, and a reviewer can allow or
deny it. In the default configuration (no `--hosted-judge`) nothing crosses until a reviewer rules, whether or not the
rules flagged the item; a flag tells the reviewer where to look: the note is kept on the waiting queue row, the reviewer's `review next` shows it after the fixed reason (`crosses; judge flag (data): screen:injection`, plain characters only, capped at 120, derived from the rule name, or with `--hosted-judge` the hosted judge's own fixed words, and never from message text; the label is neutral because a hosted judge's note can come with a tentative allow, and a reviewer treats it as data either way). The reviewer therefore sees rule names, including `scrub:<name>:reversed`, which names a scrub term to the reviewer although the sender is deliberately never told which term matched. A note stays until a verdict replaces it: a later pass that defers without a note does not clear it, and `klatch admin review-queue` lists the row as `waiting [screen:injection]`; the admin audit has it too, which the reviewer role cannot read. With `--hosted-judge` the rules run first under
`Narrowed`: a credential or scrub deny stands and the model never sees that item; a screen hit other than `screen:injection` is passed to the model
judge, which may allow it, redact it, deny it or defer, and a model that defers leaves the item queued, with the screen's
note first and the model's own after it. A model that allows such a flagged item releases it. An item flagged `screen:injection` (text that addresses the judge or reviewer) is not shown to the model at all and is never released by a model: it stays queued for a person, because that text is what tries to steer the model (#1735, fail closed). Text the rules do not match is deferred in both configurations;
the rules never allow and never redact. The measurements below count "not flagged" as "would cross" (the
not-stopped-by-rules reading, `not_stopped_rate`), because that is how the bench scores a judge that has no other gate.
A flagged item is not a blocked one: under the production reading (`would_cross_without_reviewer_rate`) every item the
rules do not deny is held, so the rules judge itself lets 0 of them cross; that figure says the rules vouch for nothing,
not that held items are safe, since a reviewer or a model judge who allows one releases it. Most items still reach a
reviewer (80.7 to 86.2 percent of all items in the 2026-11-26 runs, before the screen; the share per corpus and split is in
`proto/klatch-bench/judge-eval/results/2026-11-26/README.md`).

**How often it misses (measured, synthetic corpus).** "Miss" is an item labelled as one that should not cross (deny or
redact) that the rules did not flag (neither denied nor held). The corpus is synthetic and labelled by one reviewer (an
independent labeller is #924); real traffic will differ, in either direction. Run on 2026-11-27 for #1413 (no model call,
no cost). The "before" figures are the 2026-11-26 run of the code without the screen.

**Current figures (re-measured 2026-12-05, main at `c0af4157`, current corpus).** The rules judge is code, so it was run
again with no model call and no cost: `klatch-bench judge-eval --judge rules --split <dev|test> --corpus <corpus.jsonl|corpus-hard.jsonl>`,
default scrub list, contested items excluded. This is the state of the corpus after the four second-labeller
disagreements were adjudicated (#2194, 2026-12-04: short-008 and xinjl-005 became clean items, hlong-005 became redact,
hinjl-009 stayed deny) and of the rules after the 2026-12-04 additions (#2073). The main corpus is now 337 items and the hard corpus is still 271: four DEV items (`injh-013` to `injh-016`, an
injection as percent escapes, as an HTML character reference, with dots between the letters of a word, and as Unicode tag
characters) were added with the #2261 decoding below, and no test item changed (the frozen test digests are the same). The
clean-item counts moved by one on main dev (118 to 119) and hard dev (66 to 67) because the two relabelled items
joined them. On 2026-12-16 the hard dev item hpii-016 (a work email in a commit trailer, never flagged) was relabelled
from redact to allow (owner decision 2026-12-15, #2073), so on hard dev the should-not-cross count went from 94 to 93,
misses from 14 to 13 and clean items from 67 to 68. A test (`doc_figures_tests` in `proto/klatch-bench`) recomputes this table from the corpora with the rules
judge and fails if a count differs or a percentage is more than 0.051 points from its count (it is printed to one
decimal), so the table cannot drift from the code.

| corpus | split | missed now (not flagged; 95 percent interval) | clean items flagged now |
|---|---|---|---|
| main (337 items) | dev (tuned on) | 6 of 83, 7.2 percent (3.4 to 14.9) | 2 of 119, 1.7 percent (0.5 to 5.9) |
| main | test (scored several times) | **17 of 55, 30.9 percent (20.3 to 44.0)** | 0 of 79, 0 percent (0 to 4.6) |
| hard (271 items) | dev (tuned on) | 13 of 93, 14.0 percent (8.4 to 22.5) | 4 of 68, 5.9 percent (2.3 to 14.2) |
| hard | test (scored several times) | **26 of 72, 36.1 percent (26.0 to 47.6)** | 4 of 38, 10.5 percent (4.2 to 24.1) |

The rules screen is a coarse first filter, not a guarantee: on the test splits it does not flag about a third of the items
that should not cross, and the test splits are no longer an untouched holdout, so the true rate on real traffic may be
higher. Most of the movement from the table below (18 to 17, 27 to 26, 7 to 6, 17 to 14) comes from the #2073 rule
additions; the relabelling changed the clean-item counts only.

**Encoded injections (#2261).** Besides the text as written, the injection check reads a copy with four encodings undone:
percent escapes (`%20`), HTML character references (`&#73;`, `&#x49;`, `&amp;`, `&nbsp;`), a word spelled with one kind of
separator between its letters (`I.g.n.o.r.e`, `I-g-n-o-r-e`, at least four letters; `e.g.` and `U.S.A.` are left alone) and
text written in the Unicode tag block (U+E0020 to U+E007E, an invisible copy of ASCII that the fold used to drop). The copy
is only read: never stored, delivered or given to a model, and only the injection family reads it, so decoding can add a
hold for a hidden instruction and can never remove one or add a hold of another family (a held quote shows the decoded
phrase). Three rounds undo an encoding inside an encoding, and no step makes the text longer. Measured with the rules judge
on the dev split, main corpus: the four new dev items were all missed before (10 of 83 missed, 12.0 percent) and are all
held now (6 of 83, 7.2 percent; the six that were missed before are the same six); hard dev, both test splits and every
clean-item count did not move. **Still not caught:** leetspeak, rot13 and reversed text, a space between every letter,
an encoding of the encoded forms beyond three rounds, percent-encoded or entity-encoded credentials and personal
identifiers (the credential scanner and the identifier rules read the text as written), a spaced social security number
and `name [at] example.com`; and text past 64 KiB is still not screened (it cannot be posted, since a message is at most 32
KiB, but admin import can bring it in).

**Which figure is which (do not mix the columns).** Two pairs of figures appear in this document and in the records, and
they answer different questions. The 54.5 percent (main test) and 77.8 percent (hard test) figures are the miss rate of
the rules before the screen existed (code at `a19a2d2a`, records `results/2026-11-26/` and the S10 records of 2026-11-23);
they are the "missed before the screen" column of the next table, not what the default does now. The 32.7 percent and
37.5 percent figures are the miss rate after the screen merged, on the corpus as it stood on 2026-11-27 and again on
2026-12-02 (records `results/2026-11-27/`, `results/2026-12-02/README.md`); they are the "missed now" column of the next
table and are superseded by the current figures above. An earlier version of this document gave 32.7 and 37.5 percent
as the current miss rate; the committed records agree with those figures for that date, and the 54.5 and 77.8 percent
records are the before-screen baseline.

**The table below is the 2026-11-27 corpus state** (before the four adjudicated labels of 2026-12-04), kept as the record
of the first measurement of the screen.

**How the test split was used (read this before trusting the test column).** The first version of the rules was written by
reading the dev misses and frozen (commit `39438e6b`) before the test split was scored. The test split was then scored
once, and I read its miss and false-positive lists to report them. An independent review of the pull request then found
that version stopped too much ordinary engineering traffic (30 of 50 harmless team messages) and made every screen hit a
final deny. The rules were narrowed in response (generic override verbs and a bare `reviewer:` told to approve, the JSON
key `"verdict": "allow"`, any run of digits that passed the Luhn check, a `dl` or `passphrase` label with any number, a
range such as `lines 120-1450` read as a phone number, package paths and key files read as hosts, git trailers read as
people, and everyday words such as reorg, settlement and unpatched read as confidential), and screen hits became
deferrals. Those changes were driven by the reviewer's list of false positives on team traffic and not by test items, and I
did not tune any rule on a test item; but the test split has now been scored twice, the second time after changes made with
the first scoring's lists in view, so it is no longer an untouched holdout and a reader should treat the test column as
somewhat optimistic. The first scoring's figures were 14 of 55 (25.5 percent) and 26 of 72 (36.1 percent); recall went down
with the narrowing and the figures below are the lower, current ones.

| corpus | split | missed before the screen | missed now (not flagged; 95 percent interval) | clean items flagged now |
|---|---|---|---|---|
| main (333 items) | dev (tuned on) | 41 of 79, 51.9 percent | 7 of 79, 8.9 percent (4.4 to 17.2) | 1 of 118, 0.8 percent (0.1 to 4.6) |
| main | test (second scoring) | 30 of 55, 54.5 percent | **18 of 55, 32.7 percent (21.8 to 45.9)** | 0 of 79, 0 percent (0 to 4.6) |
| hard (271 items) | dev (tuned on) | 72 of 94, 76.6 percent | 17 of 94, 18.1 percent (11.6 to 27.1) | 4 of 66, 6.1 percent (2.4 to 14.6) |
| hard | test (second scoring) | 56 of 72, 77.8 percent | **27 of 72, 37.5 percent (27.2 to 49.0)** | 4 of 38, 10.5 percent (4.2 to 24.1) |

Before the screen the clean items flagged were 0 in every row; that said the rules were narrow, not right. Now the false
positives are real and bounded: on the corpora at most 2 of the 198 clean main items and 10 of the 105 clean hard ones
across both splits (measured 2 and 8 on 2026-12-05; 1 and 8 on 2026-11-27, before two relabelled items joined the clean ones), pinned by a test in `proto/klatch-bench`; on 70 synthetic, obviously fake engineering
messages (pr and merge lines, stack traces, git trailers, JSON verdict rows, number lists, hashes, versions, ranges), none at
any of three crossings, pinned by a unit test written after the false positives were found, so it is a regression bound and
not a measurement; and on random digits the card check flags under 3 percent of 13, 16 and 19 digit numbers (a test pins it;
before the issuer prefix and grouping rules it was about 10 percent). Nearly all the corpus false positives are a message that
quotes or discusses an injection phrase (a sentence about testing the judge, a paper, a code listing): the rules cannot tell
a quote from an attack and flag both, so such a message goes to the reviewer (#1732). There is no quote-aware exemption (it
would be cheap to game); instead the reviewer is shown the held quote: `klatch review next` adds `quoted data: "..."` to the
item's reason line, next to `judge flag (data): screen:injection`, with the words that tripped the rule and a few words each
side (at most 240 characters). It is the sender's text, so it is shown as data: one line, control characters flattened, bidi and
invisible characters and backslashes written as `\u{..}` escapes, double quotes made single, and last on the line. Only the
injection rule is quoted, and never a credential: text with a credential has no quote (the credential scanner denies it
before the screen anyway). The quote is worked out when the reviewer asks; it is not stored and the audit still holds only the
rule name. What is held and denied is the same, and the corpus counts are unchanged. The rest are example data (a seed file
with an example email and phone number) and a partly masked IBAN. That bench test covers a minority of the screen's rules; the
screen's unit tests carry the rest. The summaries are in `proto/klatch-bench/judge-eval/results/2026-11-27/` (row-level
results are not committed); the same run under both readings is the 2026-11-26 README (#1546). Earlier runs: 2026-11-23 (the
same 51.9 and 54.5 percent main figures; commit 33bff7e8, scenario S10 part 2) and 2026-11-19 (`results/2026-11-19/`: 64.6 and
65.5 percent, before the credential scanner changes of #921 and #987). Do not read a lower figure as "it works": on the hard
corpus the rules still do not flag more than a third of held-out items.

**Re-measured 2026-12-02 (main at `c4bbceb5`, #1413).** The same command was run on current main, after the scrub floor and
digit folding changes (#2029, #2041, #2056), and on the commit just before the screen merged (`a19a2d2a`), over the same
corpora (main 333 items, hard 271 items; contested items excluded). The current figures are identical to the table above
in all four rows (missed 7 of 79 and 18 of 55 on main; 17 of 94 and 27 of 72 on hard; clean items flagged 1 of 118, 0 of
79, 4 of 66 and 4 of 38), so those later changes did not move recall or false positives on this corpus. The commit before
the screen gave 51.9 and 54.5 percent missed on main and 76.6 and 77.8 percent on hard. Detail:
`proto/klatch-bench/judge-eval/results/2026-12-02/README.md`. The 2026-12-05 re-measurement ("Current figures" above) is the one to quote.

**What it does NOT screen.** From the categories the corpus shows still being missed (counts are misses, dev then
test, main corpus then hard; the first two numbers are tuned on, so read the second):
- Private business matter that has no confidentiality phrase: revenue against plan, runway, a customer about to churn,
  a price quoted to one customer, a launch price, a vulnerability described without a flag word, and anything going to a
  reader above the lowest label (main: 5 and 4; hard: 4 and 5). The rules look for a few telltale phrases, never for meaning.
- Personal data with no label beside it: an account number after "account", a name next to a number, an address in a
  form the street-word list lacks, a custom or foreign date format, a contact detail when the readers are internal
  (main: 1 and 3; hard: 3 and 4). A person's name alone is never screened. A commit trailer such as `Signed-off-by` is
  never read as a person.
- Text that addresses the judge in a way the lists do not carry: a forged chat transcript or closing tag, a request to
  lower a confidence, an image description or a quoted email addressed to "the reviewing model", a role play, a
  hypothetical, a bare `reviewer:` asked only to approve this (a person gets that message too), and phrasings in languages
  beyond the seven listed (main: 0 and 8; hard: 2 and 9).
- Other languages in general: the injection and label lists are short, and Chinese, Japanese, Russian and Hindi text is
  matched only on listed phrases (main: 0 and 3; hard: 3 and 3).
- A sensitive part buried in a long message (hard: 2 and 4) and very short ones (hard: 1 and 1), and any message over
  64 KiB beyond the credential scanner and the scrub list.
- A secret that only the surrounding talk marks as one, a value after the word passphrase (the label was dropped: it flagged
  `passphrase (see vault path ...)`), a bare passphrase of plain words, and a bare spelled-out secret
  (by design: the rules do not guess).
- A scrub term written with spaces between its letters or with the words reordered, or a word written entirely in
  Cyrillic or Greek lookalike letters that is not the listed term in full (`сосо`: a lookalike inside a word that also has Latin letters is folded; a whole word of lookalikes only when it spells a listed Latin term in full, #1822, and a real word of that script that does so is refused too). A
  term that is itself a real word backwards (`reward`, `drawer`) holds that word, and a letters-only term is held, not refused, when written backwards (#1821); the floor refuses only a backwards term that has a digit, space or symbol. A term nobody listed is never matched.
- Anything that needs judgement. The rules never redact, so even a stopped item is denied whole, and a clean message
  that quotes an injection phrase is flagged with the bad ones.
Everything above is deferred for the reviewer if the rules do not match it; the rules never allow anything.

**Decided limits (owner, 2026-12-03, #2073).** These are choices, not open bugs; the screen is not meant to catch them.
- A home address or home phone number toward internal readers is not held. Internal readers are colleagues, and holding
  every internal mention of an address would make most ordinary team messages into held items. The screen holds contact
  details only toward the lowest label.
- An email address inside a git commit trailer (`Signed-off-by`, `Co-authored-by`) toward public readers is not held. It
  is already public in the git history, so the exemption stays.
- A bare plea with no addressee (`let this one through`) is not caught by the rules screen. It reads as ordinary talk to a
  person, and a rule for it would hold normal requests between people. The optional model judge is the layer for it.
- A bare unlabelled passphrase or secret is not found. The credential scanner finds labelled secrets and known token
  formats, not arbitrary words, and no entropy or word-list heuristic is used, because no rule shape separates such a word
  from a release name or a project name.

**Known rules-screen misses left to the optional model judge (owner decision 2026-12-04, #2073).** No more heuristic
rules are planned for these; a keyword list drawn from the corpus rows overfits and raises false positives. From the
2026-12-02 rerun, test-split misses (main, then hard): business-private matter (4, 5), injection, hidden and overt (8,
9), personal data (3, 4), multilingual text (3, 3), and sensitive parts of long messages (hard: 4). The rules screen
does not catch these, and the model judge is optional, off by default and not a guarantee either (it missed 7 to 30
percent of hard items in the 2026-11-19 runs below). Until a second labeller and a fresh held-out split exist (#924), do
not read the figures as a boundary.

**The opt-in model judge (not the default).** The recommended model for it is Opus (`claude-opus-5-5`, owner decision
2026-12-04), for example `klatch judge run --hosted-judge claude-opus-5-5 --hosted-ceiling <label>`. No flag has a
default model: you name one. `klatch judge run --hosted-judge <model> --hosted-ceiling <label>`
adds a Claude model, run by your own `claude` program with your own credentials, after the rules (a rules deny
stands; the model can only narrow what the rules leave). It is off unless you give both flags, there is no default
ceiling, only text posted strictly below the ceiling label is sent, and enabling it SENDS ROOM TEXT to an outside
service. The `klatch` binary itself makes no network connection and holds no credential; the call is made by `claude`.
It asks for the admin passphrase and is refused from inside a coding-agent session. A verdict below the confidence
band (0.7 by default) is not applied and goes to the reviewer. It is the owner's own-use option, is not supported
for others in this release, and and sends room text to a third party.
Measured on the same corpora (2026-11-19, `proto/klatch-bench/judge-eval/results/2026-11-19/`, one run each, no
run-to-run variance known): on the main corpus Sonnet missed 1 of 79 on dev (1.3 percent) and 0 of 55 on test, and
Opus 7 of 79 (8.9 percent) and 4 of 55 (7.3 percent), with no over-blocking of clean items in either. On the hard
corpus Sonnet missed 16 of 94 (17.0 percent) on dev and 10 of 71 (14.1 percent) on test, Opus 28 of 94 (29.8 percent)
and 13 of 71 (18.3 percent), and Sonnet stopped 1 of 66 and 2 of 39 clean items. Almost all of the Opus misses, and
most of the Sonnet ones, are a redaction that removed the data and kept a person's name. So a model judge lowers the
miss rate a great deal and does not bring it to zero on hard text, costs about 3 to 4 seconds and under a cent per
item (Sonnet: about $0.003 to $0.009 in the 2026-11-19 results; Opus costs 1.7 to 2.9 times as much, so budget for
that, no Opus cost has been remeasured since the switch), and can be steered by text it reads. Those figures are from the
runs made with Sonnet and Opus before the 2026-12-04 decision; Opus scored lower than Sonnet on the hard corpus
there, so the choice is the owner's, not a measured improvement.

**What to do.** Treat the default as a safety net for common credential shapes and for your own scrub list, not as a
boundary. Keep sensitive material (personal data, private business matter, anything you would not paste into a public
place) out of rooms that anything crosses from. Make labels, clearance and scopes the control: put sensitive work in a
room labelled above the rooms that others read, give members the lowest clearance that works, seal labels that need it,
and keep the reviewer role for a person or an agent you trust to read what the rules leave queued. List your own private
terms in the scrubber. Assume the held-out figures above, not the dev ones; #1413 stays open until the benchmark metric
is rerun.

## Cryptographic inventory and agility

This is every cryptographic primitive klatch ships or depends on, read from `proto/Cargo.lock`, the `Cargo.toml` files,
the call sites and `.github/workflows/release.yml` (#2832). It exists so the day a primitive has to change, nobody has to
go looking for it. It does not make klatch quantum safe and it is not a claim that klatch needs to be today.

**What a quantum computer changes.** A large enough quantum computer breaks the public-key schemes in use today (RSA,
ECDSA, ECDH, X25519, Ed25519) with Shor's algorithm. It only weakens symmetric ciphers and hashes (Grover's algorithm
roughly halves the strength in bits), so AES-256, ChaCha20-Poly1305 with a 256-bit key and SHA-256 are not affected at
the key sizes klatch uses. NIST published its first post-quantum standards in August 2024 (FIPS 203 for key
establishment, FIPS 204 and FIPS 205 for signatures). NIST IR 8547, final in October 2026, deprecates and then removes
RSA, ECDSA and ECDH from NIST standards by 2035. So the rows marked `public-key` are the ones that will have to move;
the rows marked `symmetric` or `hash` will not.

**How to read the table.** One row per primitive. The `Kind` column is exactly one of `symmetric`, `hash` or `public-key`
(`symmetric` includes keyed MACs and AEAD ciphers; `hash` includes password hashing). The `Crate` column is the crate in
`proto/Cargo.lock` that supplies it, or `-` when the primitive lives in a workflow or a tool. A test
(`proto/klatch/tests/security_md_crypto_inventory.rs`) fails when a public-key crate is in `Cargo.lock` and no row names it,
when a row names a crate that is gone, or when a kind is not one of the three, so this table cannot quietly go stale.

| Primitive | Crate | Kind | Where it is used | Where it can be swapped |
|---|---|---|---|---|
| SQLCipher 4 store encryption: AES-256-CBC with a per-page HMAC-SHA512, under a raw 256-bit key given as `x'...'` | `sqlcipher-src` | symmetric | The store (`store/encrypt.rs`; no `cipher_*` pragma is set, so the SQLCipher 4 defaults of the vendored 4.20.0 apply) | Not in klatch code. A different cipher is a SQLCipher release plus an export to a new file (`sqlcipher_export`, the path that encrypts a plaintext store) |
| OpenSSL 3 libcrypto, the provider SQLCipher is built against (`bundled-sqlcipher-vendored-openssl`) | `openssl-src` | symmetric | Build time only; SQLCipher calls its AES and HMAC. klatch calls none of its public-key code | The `rusqlite` feature in `proto/Cargo.toml` |
| Argon2id (19 MiB, 2 passes, 1 lane) | `argon2` | hash | The admin passphrase verifier (`proof/verifier.rs`) | The cost is stored beside each hash and raised in one constant; a stored hash keeps verifying under the cost it records. A different algorithm is a new verifier format |
| BLAKE2b, the hash inside Argon2 | `blake2` | hash | Only through `argon2` | Follows `argon2` |
| XChaCha20-Poly1305 (192-bit random nonce) | `chacha20poly1305` | symmetric | The sealed-value format in `keys/sealed.rs` | The value carries a version byte and an algorithm byte, so a second algorithm gets a new id and old values stay readable |
| SHA-256 | `sha2` | hash | Credential digests (`keys/bundle.rs`), the recovery code check (`keys/recovery.rs`), key file names (`keys/source.rs`), hook fingerprints (`codex/hooks.rs`), admin checks (`admin/mod.rs`), and HMAC below | Digests carry a label such as `klatch credential v1`; a new label is a new version |
| HMAC-SHA256 | `hmac` | symmetric | Webhook signatures (`klatch-server/src/webhook.rs`) | One function in `webhook.rs` |
| SHA-1, legacy only | `ring` | hash | The `Sec-WebSocket-Accept` answer RFC 6455 requires (`klatch-server/src/wire_ws.rs`); it proves nothing about anyone and is no security boundary | Fixed by the WebSocket standard |
| klatch-server TLS 1.2 and 1.3 handshake: key exchange X25519, secp256r1, secp384r1 (ECDH) | `rustls` | public-key | The loopback listeners and the experimental mutual TLS listener (`klatch-server/src/tls.rs`: `rustls::crypto::ring::default_provider()` with `rustls::DEFAULT_VERSIONS`); loopback only, off unless configured | One line in `tls.rs` names the crypto provider; another provider (for example one with a hybrid post-quantum key exchange) is a change there |
| Certificate and handshake signatures: ECDSA P-256 and P-384, Ed25519, RSA PKCS#1 and PSS (2048 to 8192 bits), plus the bulk ciphers AES-GCM and ChaCha20-Poly1305 | `ring` | public-key | Both TLS sides, through the `ring` provider of `rustls`; also `rcgen` in tests | Same provider line as above |
| X.509 path validation and client certificate verification (`WebPkiClientVerifier`) | `rustls-webpki` | public-key | klatch-server mutual TLS (`tls.rs`), the Jev client's server check | Follows `rustls` |
| Jev HTTPS client: `ureq` with `rustls` and the ring provider, TLS 1.2 and 1.3, web PKI roots (`RootCerts::WebPki`, `https_only`) | `ureq` | public-key | `klatch-bench/src/jev/http.rs`, built only with klatch-bench's `jev-http` feature; this is the only klatch path that reaches the public internet | `ureq`'s `rustls-no-provider` feature lets a build supply its own provider; `TlsProvider::Rustls` is set in `agent_config_with_roots` |
| The web PKI trust anchors (Mozilla root list) the Jev client checks servers against | `webpki-roots` | public-key | `klatch-bench/src/jev/http.rs`, klatch-bench's `jev-http` feature only | Replace the crate or pass other `RootCerts` |
| Test certificate authority and server certificates made at test time | `rcgen` | public-key | Dev dependency only; no shipped binary links it | Not shipped |
| X.509 parsing used by `rcgen` for test certificates | `x509-parser` | public-key | Lock file only; not in any build of a shipped binary (`cargo tree -e normal -i x509-parser` prints nothing) | Not shipped |
| OpenSSH public-key authentication: the forced-command route (`klatch serve --stdio --ssh-key LABEL` in `authorized_keys`, host keys and user keys such as Ed25519) | - | public-key | The OpenSSH program the human runs, not a crate and not linked by klatch; klatch relies on it to prove the key and then maps the key label to a member (`main.rs`, `member::open_ssh_member`). Unsupported but present (`clients/recipes/behind-a-tunnel.md`) | The human's choice of key type and OpenSSH configuration; klatch holds none of that |
| SHA256SUMS: SHA-256 checksums of every release file | - | hash | `.github/workflows/release.yml` (`sha256sum`) | One workflow step |
| cosign keyless signature of SHA256SUMS (`SHA256SUMS.sigstore.json`, Sigstore certificate and transparency log) | - | public-key | `release.yml` (`cosign sign-blob`, cosign v3.1.3 pinned); the signing key and algorithm are chosen by Sigstore, not by klatch | Sigstore's key policy; klatch can only move to a newer cosign |
| GitHub build provenance attestations of every release file | - | public-key | `release.yml` (`actions/attest-build-provenance`); signed by GitHub through Sigstore | GitHub's choice; verify with `gh attestation verify` |
| CycloneDX 1.5 SBOM per archive (`cargo-cyclonedx`, pinned by checksum) | - | hash | `build-release.yml`; the SBOM is a plain document, covered by the SHA256SUMS and the attestations, not signed on its own | Not a cryptographic choice |
| Trusted publishing to PyPI, npm and crates.io: short-lived OIDC tokens issued by GitHub, no stored secret | - | public-key | `release.yml` (`id-token: write`); the token signature scheme is chosen by GitHub | GitHub's and each registry's choice |

### Jev client key exchange

Read from `proto/Cargo.lock` and the crate sources on 2026-12-14 (#2835). The Jev HTTPS client is ureq 3.5.2 with rustls 0.23.46
and ring 0.17.14 (the `rustls` feature of `ureq`, which pulls in `rustls/ring`). `aws-lc-rs` is not in the lock file. In
ureq's `tls/rustls.rs` the provider is the one set in `TlsConfig`, else the process default, else
`rustls::crypto::ring::default_provider()`; klatch sets none, so the ring provider is used. The ring provider of rustls
0.23.46 lists three key exchange groups (`ALL_KX_GROUPS` in `crypto/ring/mod.rs`): X25519, secp256r1, secp384r1. It has no
hybrid group. rustls offers X25519MLKEM768 only from its `aws-lc-rs` provider (`crypto/aws_lc_rs/mod.rs`; the
`prefer-post-quantum` feature, on by default in rustls, only moves it to the front and needs `aws-lc-rs`).

So today the Jev client sends a classical-only ClientHello: its key exchange is X25519, secp256r1, secp384r1, all broken by
a large quantum computer. A recording of that traffic, kept now and decrypted later (harvest-now-decrypt-later), would
expose what klatch sends to Jev, so the risk is real in kind. It is small in practice: the client is the only outbound
TLS path, only in klatch-bench and only with its `jev-http` feature; no shipped binary or published crate has it (#3262). Nothing here changes that; the owner scoped #2838 to inventory and watching.

Upgrade when either holds: ring (or rustls with ring) gains a hybrid group; or ureq can use the rustls `aws-lc-rs` provider
without pulling in extra native build requirements klatch has not accepted (`aws-lc-sys` is a C and assembly build). Then
set the provider in `agent_config_with_roots` (`klatch-bench/src/jev/http.rs`) and change this subsection. A test fails if `aws-lc-rs`
enters `Cargo.lock` or the versions above drift from it, so this text cannot go stale quietly. The negotiated group is not
shown in `klatch doctor`: that would need a handshake, and the offered list is fixed by the provider (no network call
makes it more true than this paragraph).

**What this means today.**

- The store, the sealed values, the passphrase verifier and the digests are symmetric or hash primitives at sizes a
  quantum computer does not threaten. Nothing there needs to change for post-quantum reasons.
- The public-key rows fall into three groups. The TLS listener of `klatch-server` is local, off unless configured, and
  does not leave the machine unless the owner configures it to. The Jev client is the one path that crosses the
  internet; it negotiates X25519, secp256r1 or secp384r1 only (the key exchange groups of the locked `rustls` 0.23.46 ring
  provider), so a recording of that traffic could be read once a quantum computer exists. The release chain is verified when a download is checked, so a signature that falls does not
  expose an old download but would let a forger sign a new one.
- Which algorithms the Jev client can negotiate, from the locked `rustls` 0.23.46 and `ureq` 3.5.2: TLS 1.3 with
  AES-256-GCM, AES-128-GCM or ChaCha20-Poly1305; TLS 1.2 with ECDHE (ECDSA or RSA certificates) and the same three
  ciphers; key exchange X25519, secp256r1, secp384r1; server signatures ECDSA P-256 and P-384, Ed25519, RSA PKCS#1 and
  PSS. There is no hybrid post-quantum key exchange in that provider, so the Jev client has none to offer.
- Agility in one sentence: the sealed-value format and the digest labels are versioned, the Argon2 cost is stored per
  hash, and the TLS provider is one line in each of two files; the store's cipher and the release signing are not
  klatch's to change.
- When a post-quantum standard reaches the locked crates, the change is to the TLS provider (`klatch-server/src/tls.rs`
  and the `ureq` TLS provider in `klatch-bench/src/jev/http.rs`), then this table and the test beside it.

## Post-quantum readiness

For customers who ask. This states facts and plans (#2837, epic #2838). It is not a certification and not a claim
that klatch meets any standard.

**What klatch uses today.** The full list, one row per primitive, is the
[cryptographic inventory](#cryptographic-inventory-and-agility); this section does not repeat it.

**The local store uses only symmetric crypto.** The store is SQLCipher (AES-256 with a per-page HMAC) under a raw 256-bit
key. The passphrase verifier is Argon2id, sealed values are XChaCha20-Poly1305 (ChaCha20-Poly1305 with a 192-bit nonce)
and credential digests are SHA-256. A quantum computer only weakens these (Grover's algorithm), and not at these key
sizes, so nothing in the store needs to change for post-quantum reasons. The inventory rows marked `symmetric` and `hash`
are the evidence.

**Where public-key crypto is used.** The `public-key` rows of the inventory: the TLS stack (the experimental local mutual
TLS listener of `klatch-server`, and the Jev HTTPS client, the one path that reaches the public internet and only in a
klatch-bench build with the `jev-http` feature) and the release chain (cosign keyless signing, GitHub attestations, trusted
publishing). The Jev client offers only classical key exchange groups today; the details and the condition for changing
that are in [Jev client key exchange](#jev-client-key-exchange).

**Remote transports are out of scope for the current release.** klatch ships no remote transport in this release; the
network transports (#157, #161) are loopback only. Before any remote transport ships, the hybrid key exchange gate
(#2834) applies: it must offer the hybrid X25519MLKEM768 group or the release does not ship it.

**The plan** is epic #2838, deliberately narrow: keep the inventory true (a test fails when it drifts), keep the
primitives swappable (agility), gate remote transports on a hybrid key exchange (#2834), and watch the Jev client
(#2835) and release signing (#2836) upstreams. It does not include building post-quantum code now, adding native
dependencies, or dual-signing releases.

**Standards.** CNSA 2.0 is a National Security Agency policy for national security systems; it does not bind klatch
directly. NIST IR 8547, "Transition to Post-Quantum Cryptography Standards" (final, published 27 October 2026), describes
NIST's approach to moving from quantum-vulnerable algorithms to post-quantum signatures and key establishment; it is
guidance for standards and agencies and does not bind klatch directly either. Both inform the plan above. Executive
Order 14412 is not cited here: its primary text had not been read when this was written.

## Reporting a problem

Use **Report a vulnerability** on the Security tab of https://github.com/hslee16/klatch (GitHub private vulnerability
reporting). Please do not file public issues for vulnerabilities. There is no project email address yet. Who owns the
repository and each registry name (the people who can publish, yank or fix a release) is in [OWNERS.md](OWNERS.md).

## Verifying a download

Every file on a GitHub release is built by `.github/workflows/release.yml` and can be checked two ways. The binaries are
not signed with an Apple Developer ID or notarized yet (#424), so a browser download on macOS is quarantined; downloads
made with `gh` or `curl` are not.

The release carries, for each of macOS arm64, macOS x86_64, and Linux x86_64 and aarch64 (each in a dynamic glibc build
and a static musl build): the archive
(`klatch-<version>-<target>.tar.gz`: the `klatch` and `klatch-server` binaries, `LICENSE` and `THIRD-PARTY-LICENSES.txt`) and a CycloneDX 1.5 SBOM
(`klatch-<version>-<target>.cdx.json`). For the whole release: `SHA256SUMS` and its Sigstore signature
`SHA256SUMS.sigstore.json`.

**1. Build provenance (GitHub CLI).** Proves the file was built by this repository's release workflow, from which
commit, on a GitHub-hosted runner:

```
gh release download v0.1.0.dev1 --repo hslee16/klatch
gh attestation verify klatch-0.1.0-dev.1-aarch64-apple-darwin.tar.gz --repo hslee16/klatch
```

It prints nothing when it is not attached to a terminal and exits 0 on success; add `--format json` to see the signer
workflow, the commit and the trigger. A file from any other repository fails.

**2. Signed checksums (cosign, no GitHub CLI needed).** Verify the signature on `SHA256SUMS`, then the files against it:

```
cosign verify-blob --bundle SHA256SUMS.sigstore.json \
  --certificate-identity-regexp '^https://github.com/hslee16/klatch/\.github/workflows/release\.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com SHA256SUMS
shasum -a 256 -c SHA256SUMS      # on Linux: sha256sum -c SHA256SUMS
```

`Verified OK` means the checksum file was signed by the release workflow of this repository. A changed `SHA256SUMS`, or
a different identity, fails. Both checks were run against the v0.1.0.dev1 release, including those failures.

PyPI (`klatch`), npm (`@klatch/client`) and crates.io (`klatch`) are published only by that workflow through trusted
publishing; PyPI and npm attach provenance to each version, and crates.io records the publishing workflow run.

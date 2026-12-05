# Internal adversarial security review, 2026-12-05

Ticket #167, epic #152. Owner decision 2026-12-05: review internally first so an outside reviewer starts clean.
Method: hostile read-only review of the code at main (7fae1658), with throwaway experiments only (temp HOME, KLATCH_HOME,
KLATCH_KEY_DIR, XDG_STATE_HOME; no live key store, no ~/.klatch, no Keychain, no model calls, no network). The prebuilt
binary used for experiments is dated 2026-12-02, older than PR #2148 (store file modes), so file modes were not judged
from it. Result: **no high findings**; 3 medium, 15 low or informational.

## Findings

| Ticket | Severity | Area | Finding | Evidence |
|---|---|---|---|---|
| #2245 | medium | a | A plaintext SQLite file put in place of the store is silently adopted and encrypted under the real key | reproduced; `member/custody.rs` `open_store_in`, `store/encrypt.rs:105-131` |
| #2246 | medium | f | `klatch admin recover` takes the recovery code (the store key) as argv | code: `admin/mod.rs`, `admin/keys.rs:119`, `keys/recovery.rs`; `ps` visibility checked |
| #2260 | medium | c | The display-only guard test does not enforce display-only for most authority code | code: `tests/evidence_level_is_display_only.rs`; no violation found today |
| #2247 | low | f | Message text is argv only, visible in ps and history | code: `args/messaging.rs`; `tests/no_plaintext.rs` |
| #2248 | low | a | Unzeroized copies of key material | code: `keys/file.rs:57`, `keys/linux.rs:308,322`, `keys/recovery.rs`, `keys/bundle.rs` |
| #2249 | low | a | `keys::linux::unhex` panics on a malformed item and accepts a leading plus | reproduced on a copy of the function |
| #2250 | low | a | Old store key stays in the macOS Keychain after rotate-key | code: `keys/source.rs:97-116` |
| #2251 | low | a | Key file can land in the current directory (empty or relative XDG_STATE_HOME, no HOME) | code: `member/custody.rs:21-27` |
| #2252 | low | a | `FileKeys::get` and `Bundle::read` check by path then read by path | code: `keys/file.rs:44-60`, `keys/bundle.rs:118` |
| #2253 | low | d | Label key names can collide; `X-next` collides with the rotation temporary of `X` | code: `keys/labels.rs:12-20`, `member/custody/label_rotation.rs:62-110` |
| #2254 | low | e | CRL reload accepts older or smaller CRL sets; failed reload is a plain log line | code: `klatch-server/src/tls_reload.rs`, `tls_crl.rs` |
| #2255 | low | b | Unauthenticated loopback clients write unlimited refusal rows; admin refusals prints bidi characters raw | code: `loopback.rs:301-320`, `gateway/gateway/workers.rs:199`, `admin/listing.rs:59` |
| #2256 | low | d | A crossing body starting with `klatch-sealed:1:` can stall crossing release | code: `gateway/gateway/crossing.rs:160-197`, `store/sqlite/seal.rs:29` |
| #2257 | low | d | `review next` prints the message body raw to the terminal | code: `roles.rs:180-186` |
| #2258 | low | b | Failure limit time taken before the prompt blocks | code: `admin/prove.rs:124`, `proof/limit.rs` |
| #2259 | low | b | Admin prompt elides later command words | code: `admin/prove.rs` `describe_words`, `cap_words` |
| #2261 | low | d | Rules screen misses encoded, dotted, tag-character and reversed text | reproduced with `klatch-bench judge-eval --judge rules` (28 payloads) |
| #2262 | low | docs | SECURITY.md says recover and restore have no failure limit (code has one); ask refs unsealed and undocumented | code: `proof/mod.rs:479`; `gateway/gateway.rs:249` |

Details, triggers and "not verified" notes are in each ticket.

## Areas covered and found clean

Each item names the evidence. "Read" means the code was read; "ran" means an experiment or test was run.

### (a) At rest and key custody
- Key type: `Key` is zeroizing, redacted `Debug`, constant-time `PartialEq` (`keys/key.rs`, tests in the same file). Read.
- Fail closed on every source: a locked, hung or unreadable keystore never reads as "no key" and never makes a new key
  (`keys/source.rs` `open_or_create`, test `a_locked_keystore_never_leads_to_a_new_key_being_made`; `keys/linux.rs`
  `require_readable`, `require_gone`, empty secret refused at `linux.rs:298-307`; `keys/macos.rs` `absent_or_err`).
  `member/custody.rs:47` refuses to make a key for an existing encrypted store ("key is missing"). Read.
- Secret on stdin, never argv, for `secret-tool` (`keys/linux.rs:203-218`). Read.
- Key file: created `create_new`, mode 0600 from the first byte, renamed over the target; modes above 0600 refused; wrong length
  refused without printing content (`keys/file.rs`, tests). Read.
- Plaintext conversion is verified (row counts, version, `cipher_integrity_check`) and scrubbed (`store/encrypt.rs`).
  Concurrency under the directory lock. Read. (Adoption of a planted plaintext file is #2245.)
- Opening a store requires a key and refuses a build without SQLCipher (`store/sqlite/connect.rs` `unlock`). Read.
- Recovery code framing and length checks (`keys/recovery.rs`). Read.
- Worker bundle: strict one-version format, `create_new` mode 0600, read-only key source, unknown lines refused. Read.

### (b) Admin passphrase
- Verifier comparison is constant time; stored Argon2 parameters are bounded and a weak stored cost is rehashed upward in one
  transaction; the passphrase never reaches logs, argv, env or files; the verifier and counter are in reserved policy keys that
  `policy_set` refuses (`proof/verifier.rs`, `proof/mod.rs`, `store/sqlite/api/policy.rs:92-135`). Read.
- Counter is persisted, charged before the verify and re-checked inside the transaction (`proof/limit.rs` `charge`); failures
  and locks write audit rows with counts only. Read.
- Gating is exhaustive: `Route::from` is the only match over `AdminCmd`; `worker.rs:188`, `run.rs:83`, `anchor.rs:152`,
  `judge.rs:140` all call `open_and_require`; every command that prints stored text is in `prints_stored_text`
  (`admin/mod.rs:433`) and needs stdout to be the prompt terminal. Read.
- Known and documented, not re-reported: a new session gets a fresh counter (audit alarm only).

### (c) Credentials and the display-only overlay
- Expiry and revocation are checked on every use (`workers.rs:62` `check_credential`, `roles.rs:150-200` `credential_ended`,
  store failure refuses); lifetimes bounded 1 s to 30 days (no overflow); a live credential cannot be overwritten; renewal is
  atomic with revocation; token is 32 random bytes, stored as a domain-separated hash, compared in constant time.
  Reserved names refused at issue, ssh mapping and principal creation. Read.
- Declared harness is read only for a live credential and only as a closed vocabulary word (`gateway/gateway/kind.rs:143-157`);
  a full-text scan of every proto crate for the guard's tokens found no use outside the allowlists. The one real use
  (`is_credentialed` for the board's `merged:` word) is a documented display-only exception. Read and scanned. (Guard weakness: #2260.)

### (d) Label sealing and the screen
- XChaCha20-Poly1305 with a fresh 24-byte random nonce per call, versioned header, short or unknown blobs refused, tamper fails
  (`keys/sealed.rs`, tests `the_same_value_protected_twice_differs`, `a_wrong_key_a_wrong_context_and_a_changed_byte_all_fail_the_same_way`). Read.
- AAD binds message id, label and field (`store/sqlite/seal.rs:16-18`), so sealed text cannot be swapped. Read.
- A sealed label with no key refuses writes; `seal-label` is one transaction; rotation checks every text opens first and is
  crash-safe (`label_rotation.rs`, `repair_label_key`). Read.
- The rules judge is deterministic: its inputs are item text, target label and scrub list only; declared harness and sender
  claims never reach it; hand written, linear, no backtracking (`domain/judge_loop.rs:51-84`, `screen/mod.rs:57-81`). Read.
- Judge panic or timeout becomes a defer (`Breaker`, `judge_loop.rs:141-165`); release re-runs the floors (`crossing.rs:181`);
  reviewer notes limited to a small alphabet and 120 characters (`gateway/judge.rs:128-135`). Read.
- Not examined: the hosted judge prompt and output parsing, the `jev` judge, the PII and injection rule tables beyond the payloads tried.

### (e) TLS and mTLS
- Client authentication cannot be disabled: `WebPkiClientVerifier` with no optional branch, re-check in `handshake`, resumption
  and tickets off, no plaintext mode, a missing CA or a non-loopback address is refused (`tls.rs:build_config_at`, `policy.rs:94`). Read.
- CRL enforcement fails closed (expiry enforced, unusable CRL refuses the issuer's clients); reload is all-or-nothing under one
  mutex and bounded in time and count (`tls_reload.rs`). Read. (Rollback and quiet failure: #2254.)
- Hand written DER: no indefinite or non-minimal lengths, bounded length bytes, no recursion, no allocation; differential tests
  against `der_legacy.rs` (`der.rs` `tlv`). Read.
- Key, CA and CRL files opened `O_NOFOLLOW|O_NONBLOCK`, checked on the open descriptor, bounded read (`tls.rs:93-139`,
  `tls_crl.rs:152-215`). Read.
- Handshake limits: deadline before every read and write, pool and per-source caps (IPv4-mapped and NAT64 folded), session cap,
  per-connection panic catch (`tls.rs`, `tls_admit.rs`, `conn_guard.rs`). WebSocket origin: exactly one `Origin`, exact match,
  credential checked first (`wire_ws.rs:79`). Read.
- Not done: no live handshake, no fuzzing, `rustls-webpki` CRL internals not reviewed.

### (f) No plaintext in logs
- Panic hooks print file and line only (`panic_log.rs`, `klatch/src/main.rs:416`), pinned by `tests/no_plaintext.rs`. Read.
- Reload and CRL log lines are fixed templates. Children get `env_clear` plus explicit variables (`client.rs:161`,
  `claude_judge.rs:509`); `KLATCH_IDENTITY_FILE` carries a path only. RLIMIT_CORE is 0 in both binaries (`klatch/src/main.rs:416-451`,
  `klatch-server/src/main.rs:68-80`). Read.
- Gaps: argv exposure (#2246, #2247); no anti-ptrace or mlock (informational, same-user); guard tests scan top level store
  files only and drive only the CLI, `admin/secret_flow_tests.rs` matches identifier names.

## Reported but not ticketed (unverified or informational)

- Plaintext remnants after `seal-label` and `rotate-label-key` (free pages, WAL, archive inodes): no `secure_delete` or VACUUM was
  found; whether SQLCipher defaults hide it was not tested. Unverified.
- `restore` of a backup also restores that backup's revoked credentials and failure counter (read only; inherent to a restore).
- `store_key_name` truncates a hash to 48 bits and falls back to the uncanonical path if the home does not exist yet.
- `check_opens` passes `SQLITE_OPEN_URI`; a relative KLATCH_HOME beginning with `file:` would be read as a URI (same-user environment).
- `KLATCH_KEY_DIR` and `KLATCH_IDENTITY_FILE` in the environment redirect the key source (same-user).
- `secret-tool` and `busctl` are found through the inherited PATH (same-user).
- `FileKeys::put` renames without fsyncing the directory (durability, speculative).
- A TLS client certificate is not bound to a member identity (documented design).
- `eprintln!` in the server's panic hook and refusal note could panic on a broken stderr pipe (unverified).

## What was not verified overall

Runtime reproduction other than #2245, #2249 (copy of the function) and #2261; Linux behaviour; macOS Keychain behaviour; file
modes after PR #2148 (stale binary); live TLS; Argon2 guess rate; the hosted judge.

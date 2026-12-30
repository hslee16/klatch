# Security review pack for the independent reviewer (#167)

A starting kit for the person who reviews klatch's threat model, cryptographic design and implementation before the
first unmarked release (ticket #167). It was prepared in advance on the owner's decision of 2026-12-05 and refreshed on
2026-12-14 (main at `be4c02f8`, store schema 53) for the surfaces added in between; it changes no behaviour. The ticket's done-when is a written review whose findings are tickets, every high finding fixed,
and SECURITY.md published; this pack is only the map.

## Status of this pack

- **Nobody outside this project has reviewed any of this.** Every statement below was written by the project's own
  agents. The code and its tests are evidence, not a review.
- Every table row says how its claim was obtained. **read in code** means a person or agent opened the file at the
  path and read the named function, constant or type. The first pack was read on 2026-12-05; on 2026-12-14 every row
  of the first pack was read again against main at `be4c02f8`, and the rows for what changed since carry the new names.
  **taken from** a document or a ticket means the claim is that document's or ticket's (its state read through the
  GitHub API on 2026-12-14), which has not been re-checked against the code here.
- A document test (`proto/klatch/tests/security_review_pack.rs`) fails when a file path cited here stops existing, when
  a function, constant or test named in a table row stops being defined in the file of that row, when a row lacks its
  basis, when a source file that calls a crypto library is missing from the call-site tables, when the store schema
  version in `VERSIONING.md` is not the one the pack states, and when the section for seats, delivery tracking and
  questions or the three questions on replay, takeover and post-quantum posture are gone. It does not check
  that a sentence is still true. Treat every sentence as a lead to verify, not a finding.
- What the 2026-12-14 refresh found, from reading the code: each behaviour sentence of the first pack that was
  re-read (the `unlock` order and its refusals, the Argon2id cost and its bound, the 5 second Keychain read, the 10
  second `secret-tool` limit, the constant-time compares, the sealed format with its 24-byte nonce, the 80-bit ids, the
  credential liveness test, the TLS provider and no-ticket lines, the daemon peer check, the canary token) still holds
  as worded. One was imprecise and is corrected below: the key name of a store is a 6-byte prefix of the path's
  SHA-256 (`store_key_name`). What had grown is listed in the section "Seats, delivery tracking, questions and the wake
  paths", in the added names of the rows in sections A, B, E and F, and in the updated ticket states of "Known open
  limits".
- Scope of the release this is for: a public local-only 0.x pre-release (decision #419). The epic #152 was closed on
  2026-12-14 (taken from its closing comment); the gate for the first unmarked release is now the milestone "Initial
  public release gate": #167, #438 and #2834 (hybrid post-quantum key exchange before any remote transport). Remote
  exposure (#1061) is refused until the review is done (owner decision 2026-12-03).

## What the reviewer is asked to do

The ticket asks for an independent review of three things: the threat model, the cryptographic design and the
implementation. Concretely:

1. Judge whether the threat model below is the right one for what klatch ships, and whether `SECURITY.md` states
   exactly what is and is not protected, including the same-user limits.
2. Review the call sites in the next section for misuse of the libraries: key derivation, nonce handling, context
   binding, constant-time comparison, zeroization, randomness, file modes, error messages that could leak.
3. Judge whether the tests named below would catch the failures they are named for, and say what they miss.
4. File each finding as a GitHub issue. High findings must be fixed before release; the owner records the disposition
   of every finding (this feeds the checklist for #438, research/security-md-after-review-checklist.md).

Start with `SECURITY.md`, whose section "Cryptographic inventory and agility" (#2832) lists every primitive klatch ships
or depends on, one row each with its crate, kind (symmetric, hash or public-key), use and swap point; a test
(`proto/klatch/tests/security_md_crypto_inventory.rs`) keeps it in step with `proto/Cargo.lock`. The tables below say
where in the code each one is called.

Sources of truth, in this order: the code, the tests, `SECURITY.md`, `DESIGN.md` section 23 and section 32 items 1, 4,
12 and 13, `PROTOCOL.md`, `README.md`. The project's own guard tests are described in `CONTRIBUTING.md`.

## Threat model summary

All of this section is taken from SECURITY.md and DESIGN.md section 23; the code reading is in the later sections.

### The binding maxim (taken from DESIGN.md section 23)

All data is encrypted at rest and on the wire, and zero trust is inherent: a request is trusted because it is
authenticated and authorized, never because of where it comes from; identity, clearance and claims are checked on every
request; credentials are short-lived; clearance is also enforced by keys (a sealed label's key is held only by members
cleared for it, which holds for a worker bundle's own label list and not for the local keystore: the label keys sit beside the store key, and a typed cleared name with no credential gets them; a typed name equal to a credentialed member's is renamed and gets none, #2854); a breach has a small blast radius. Requirements R32 to R40 of that section list the obligations.
R40 makes external review a gate for an unmarked release.

### What is protected (taken from SECURITY.md "What is protected")

- At rest: the store is a SQLCipher database (AES-256, authenticated per page) under a random 256-bit key. A copied
  file, backup or synced folder shows no message, room, sender or time, and a changed page is detected. Archives and
  backups are encrypted the same way. Store files are mode 0600 and directories 0700 on Unix.
- Sealed labels: a label can be sealed so message bodies and payloads are field-encrypted under a per-label key, bound
  to the message id, label and field, so a moved or altered body does not open.
- Keys: a key file readable only by the user on macOS, the Secret Service or a 0600 file on Linux; never in the
  environment, a command line, a log or a crash report; zeroed from memory when dropped on a best effort basis (plain copies remain in places such as the SQL text that sets the key and the recovery code string); a recovery code restores it.
- Administration: every admin, launcher and keystore act asks for the admin passphrase typed at the controlling
  terminal (an Argon2id verifier in the store's policy), with a per-terminal lockout and a confirmation typed back.
- Credentials: worker credentials are 256-bit bearer tokens stored only as a hash, short-lived with an idle timeout and
  a cap, revocable, and checked live on every request.
- Local transports only: stdio, a Unix socket (mode 0600, peer user id checked) and loopback HTTP with a bearer
  credential; a non-loopback plaintext listener refuses to start.
- No telemetry, no update check, no outbound calls from the `klatch` binary (an audit by inspection, not a capture).

### What is not protected (taken from SECURITY.md "What is not protected")

- **A hostile process running as the same user.** It can read the key (macOS key file, Linux keystore or key file),
  attach to a running klatch, and write the store directly. Root can do anything. Owner decision 2026-12-04 (#371,
  #318, #1261): a hostile same-account process is not in the threat model for the first public release; it is a
  documented known limit. A separate OS user or a daemon owning the keys is not chosen.
- The admin passphrase proves knowledge of a typed secret, not that the caller is a person. Not stopped: a keylogger, a
  terminal a program hosts or relays, memory reads of an unlocked `klatch admin shell`, TIOCSTI injection while the
  shell window is open, and a same-user process that opens the store with the key and rewrites the verifier or the
  failure count (#1261, #1581).
- Identity: a member name is as strong as the process that typed it. A typed name that equals a credentialed member's name
  is renamed and gets no role, clearance or sealed-label keys (#2854); a typed name no credential holds still gets the
  standing of that name. A key bundle
  proves a member to the gateway, not its harness.
- A worker key bundle contains the store key, so a worker can do anything the human's klatch can do to the store; its
  credential, clearance, revocation and sealing bound it only through klatch (known limit, #2853).
- The channel push can carry the text of one short message (160 characters or fewer), with bidirectional, zero-width and
  tag characters not escaped (known limit, #2855).
- Plaintext while in use: messages are plaintext in memory and in the reading agent's context.
- A direct message is private from other members, not from the human who runs klatch, and not from a hostile process of
  yours, sealed labels included (the label keys sit beside the store key).
- The default channel-safety screening is a coarse filter with a measured miss rate, not a boundary.
- Claim text, release notes and statuses are not sealed (#378, owner decision 2026-11-21).
- Copies made before a label key rotated still open with the old label key.
- Claims are advisory to every route into a file except the claim hook.
- Loopback HTTP is plaintext TCP on one machine, defended only by the credential.
- The macOS binaries are not signed or notarized (#424).

### The same-user limits, as decided (taken from the tickets named)

- #371, #318, #1261, #1581 (all four closed on 2026-12-05 as accepted limits, #371, #1261 and #1581 with the reason
  `not_planned`; taken from the tickets): spikes #2198 (macOS, closed the same day) and #2199 (Linux, design item 519 in `DESIGN.md`)
  found no mechanism short of a signed helper (tied to #424) or a separate-uid helper that holds against a same-user
  process. The key-custody options are in design item 326 in `DESIGN.md`. Owner decisions 2026-12-04:
  Q5 no passphrase-wrapped store key, Q6 recovery code unchanged, Q7 no external KMS in the first release (a stated
  future direction).
- Per the owner decision 2026-12-05 (after #2198): a per-read human prompt is enough of a gate for the admin key on macOS in the
  first release; nothing new is built. SECURITY.md says exactly this, no more. The legacy trusted-app list, measured
  2026-12-05 on macOS 27.2.1 arm64: an item created with an empty trusted-app list triggers a Keychain dialog for a read
  from a different binary of the same user, and the read succeeded only after the user clicked Allow. This gates a human
  click, so an agent that can drive the screen or knows the keychain password can pass it; whether an agent can click the
  dialog was not tested, and the Deny path's error code was not exercised. The SecAccessControl user-presence route
  needs the keychain-access-groups entitlement and a provisioning profile (-34018 for ad-hoc and Apple Development
  signed command-line binaries; an entitled binary without a profile is killed at launch), so it is tied to Developer
  ID (#424) and not built.
- A same-user process that holds the store key can rewrite the admin passphrase verifier and rows, and a change made by
  SQL on the open store is not audited (#1261, #1581). Linux has no mechanism that holds against a same-user process
  without a daemon: only a separate-user helper held (design item 519 in `DESIGN.md`). A hostile
  process under the same account is out of scope for the first release; a signed helper or external review revisits it.
- #371, #1261 and #1581 were closed on 2026-12-05 once SECURITY.md stated the limit under "The admin key and the same-user
  limits" (PR #2294, taken from the closing comments); a test (`proto/klatch/tests/security_md_same_user_custody.rs`)
  fails if those facts are removed from SECURITY.md. #318 was closed on 2026-12-05 as an accepted limit. Closed does not
  mean solved: the limit is real and is stated, which is the owner decision; a reviewer who disagrees should say so.

## Cryptographic and key-handling call sites

Every file that calls a crypto library appears below (the document test enforces it). Paths are from the repository
root. Libraries (taken from the crate manifests `proto/klatch/Cargo.toml` and `proto/klatch-server/Cargo.toml`, read in
code): `rusqlite` with bundled SQLCipher, `chacha20poly1305`, `argon2`, `sha2`, `hmac`, `subtle`, `zeroize`,
`getrandom`, `rustls` with the ring provider, the OpenSSH program (not a crate; the unsupported ssh forced-key route relies on it for public-key proof, listed in the SECURITY.md inventory), `ring`, `tungstenite` (frame layer only), `rcgen` (a dev-dependency in both manifests). The
crate-level rule against weak or home-grown crypto is in `proto/deny.toml` (bans on md5, sha1 crates, des, rc4,
rust-crypto, openssl and others; read in code).

### A. The SQLCipher store: keying, rekeying, conversion, backup, archives

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/store/sqlite/connect.rs` | `unlock`, `rekey`, `cipher_version` | `unlock` sets `PRAGMA key` to the raw hex key first on every connection, refuses a build with no SQLCipher (empty `cipher_version`), and maps a "not a database" error to the wrong-key message without putting the key in it; `rekey` runs `PRAGMA rekey`; the open paths call sqlcipher_ready right before the open (#2538), and the ordinary open refuses a database this user cannot write (#2538) | read in code |
| `proto/klatch/src/keys/key.rs` | `generate`, `expose`, `sqlcipher_pragma` | the 32-byte key from getrandom, held in Zeroizing; the pragma value is `x'<64 hex>'` in a `Zeroizing<String>`; equality uses constant-time comparison | read in code |
| `proto/klatch/src/store/sqlcipher_init.rs` | `sqlcipher_ready`, `key_probe` | one-time SQLCipher start-up before any thread opens a database, with a probe of `PRAGMA key` (#1933); a guard test checks every open calls it | read in code |
| `proto/klatch/src/store/encrypt.rs` | `ensure_encrypted`, `convert`, `copy_once`, `verify_copy`, `check_opens`, `swap`, `scrub_and_remove`, `write_record`, `is_damaged`, `hold_alone`, `restore_backup`, `restore_backup_onto_nothing` | converts a plaintext database to SQLCipher with sqlcipher_export, checks the copy opens with the key, passes cipher_integrity_check and has the same table count and schema version, swaps it in, then overwrites and removes the plaintext; `restore_backup` verifies a backup opens under the key first. Added since 2026-12-05: the conversion writes a record (`write_record`: device, inode and length) before the swap and destroys only the file it names (#2561); an open destroys only what can be the conversion's leftover (#2364); a restore keeps the replaced store under a second name and never removes an earlier kept copy (#2366); the copy is flushed before the rename and the directory after (#2568); a damaged current store is replaced only when `is_damaged` and `hold_alone` show no other connection has it (#2365, #2362); `restore_backup_onto_nothing` installs a backup and its key on an empty machine (#2367) | read in code |
| `proto/klatch/src/store/sqlite/backup.rs` | `backup_to` | writes an encrypted backup with sqlcipher_export to a partial file (named with the process id and a counter, created 0600 before SQLite sees it) under the given key, then places it; a file that appears at the target while it runs is never replaced (#2374) | read in code |
| `proto/klatch/src/store/sqlite/archive.rs` | `rekey_archives`, `rekey_archives_in`, `copy_rekeyed`, `archive_before`, `restore_archive`, `list_archives` | archives are SQLCipher files; rekeying exports each to the new key and replaces it; listing reports a tampered archive as damaged and a plaintext one as unencrypted | read in code |
| `proto/klatch/src/store/sqlite/archive_keys.rs` | `open_archive`, `reseal_archives`, `wrap_archives` | opens an archive under the store key and re-protects label-sealed text in archives when a label key rotates or is first sealed | read in code |
| `proto/klatch/src/store/sqlite/integrity.rs` | `check_store`, `open_read_only`, `page_check` | read-only keyed open and a page integrity check for `klatch doctor` | read in code |

### B. Key sources and custody

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/keys/source.rs` | `KeySource`, `FileFirst`, `WithOther`, `create`, `open_or_create`, `default_source`, `store_key_name` | the key-store interface (get, put, delete); on macOS `FileFirst` keeps new keys in a 0600 file and migrates a legacy Keychain item on first read (#480); `store_key_name` names the key `store-` plus the first 6 bytes of a SHA-256 of the canonical store path (a name, not a secret); `WithOther` (Linux) looks in the other source (Secret Service or key file) before a key is called missing, puts a new key only in the primary, and removes the other copy on rotate and delete (#2369) | read in code |
| `proto/klatch/src/keys/file.rs` | `FileKeys`, `create_temp` | key file: `get` refuses a file with any group or other permission bit, and a file not exactly 32 bytes; `put` writes a unique temporary file (process id, counter and a random part; create_new, mode 0600 from the first byte; `create_temp`, #2370), syncs, and renames over | read in code |
| `proto/klatch/src/keys/macos.rs` | `Keychain`, `get`, `put`, `delete` | legacy login Keychain item through the in-process Keychain API with a 5 second read limit | read in code |
| `proto/klatch/src/keys/linux.rs` | `SecretService`, `detect`, `get`, `put`, `delete` | Linux Secret Service through the `secret-tool` command: the key travels on standard input, is read back as hex, and a hang is ended by a timeout; a locked keyring is an error, not "no key" | read in code |
| `proto/klatch/src/member/custody.rs` | `key_home`, `open_store`, `rotate_key`, `restore_key`, `current_key`, `label_ring`, `ensure_label_key`, `label_key` | the one place that opens the store with a key, makes the first key under a directory lock, rotates the store key (in `rotate_key_in`: the next key is stored under a second name, the archives are rekeyed, the store is rekeyed, the main key is replaced, the second name is deleted) and survives a crash between the steps | read in code |
| `proto/klatch/src/member/custody/label_recovery.rs` | `restore_label_key`, `check_opens_the_label` | puts a label key back from its recovery code only when the label has no key and the code opens a sealed text of the label, in the store or an archive file | read in code |
| `proto/klatch/src/member/custody/label_rotation.rs` | `rotate_label_key` | re-seals every message and archive of a label under a new label key | read in code |
| `proto/klatch/src/keys/labels.rs` | `label_key_name`, `LabelKeys`, `load` | per-label key names inside the safe key-name alphabet and the ring of label keys a principal holds | read in code |
| `proto/klatch/src/keys/recovery.rs` | `recovery_code`, `restore`, `frame_with`, `unframe_with`, `check` | the recovery code is the 32-byte key plus a 2-byte SHA-256 based check, Base32 in groups of four; it detects a typo, it is not authentication of its own | read in code |

### C. Sealed labels (field encryption)

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/keys/sealed.rs` | `protect`, `reveal`, `protect_text`, `reveal_text`, `looks_protected` | XChaCha20-Poly1305 with a fresh random 192-bit nonce per value; format `K S`, version byte, algorithm byte, nonce, ciphertext and tag; the context is authenticated as AAD and not stored; an unknown version or algorithm is refused before decryption; wrong key, wrong context and a changed byte fail the same way | read in code |
| `proto/klatch/src/store/sqlite/seal.rs` | `sealed_context`, `seal_text`, `open_text` | the context string is `klatch message <id> under <label> field <field>`; a sealed label without a key refuses plain text, and a plain body that looks sealed is refused | read in code |

### D. The admin passphrase and its proof

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/proof/verifier.rs` | `derive`, `create`, `verify`, `check_new`, `CURRENT`, `MAX_M_KIB` | Argon2id (version 0x13) at 19 MiB, 2 passes, 1 lane with a 16-byte random salt and a 32-byte output, the cost recorded in the stored value and bounded on parse; `verify` compares in constant time and rejects empty or over-long input without hashing | read in code |
| `proto/klatch/src/proof/mod.rs` | `prove`, `init`, `change`, `set_window` | charges a wrong attempt before checking it, per terminal | read in code |
| `proto/klatch/src/proof/recovery.rs` | `reset`, `prove_by_recovery_code`, `code_matches`, `recovery_proof_for_restore`, `recovery_proof_for_restore_onto_nothing`, `recovery_proof_for_recover` | charges a wrong attempt before checking it; `reset` and `prove_by_recovery_code` compare in constant time; the recovery code stands in for the passphrase only for recover, restore and `reset`; on an empty machine (no key, nothing at the store path) `recovery_proof_for_restore_onto_nothing` accepts a code only if the key it makes opens the backup after the full page check, under a file limit charged before the code is asked for, and a file that cannot be a backup is refused first and counted for nothing (#2367) | read in code |
| `proto/klatch/src/proof/tty.rs` | `output_is_the_prompt_terminal`, `input_and_output_are_one_terminal`, `is_controlling_tty`, `terminal_label` | decides whether the passphrase prompt and the output are one real terminal (device and inode compare) and restores the terminal on a signal; the secret is read in Zeroizing | read in code |
| `proto/klatch/src/admin/mod.rs` | `confirm_label` | the typed-back confirmation text; for a name that had to be cleaned it adds the length and the first 8 hex digits of its SHA-256 so lookalikes differ | read in code |
| `proto/klatch/src/admin/keys.rs` | `recovery`, `recover`, `rotate_key`, `rotate_label_key` | the `klatch admin` handlers for the key acts, each behind the proof | read in code |

### E. Credentials, bundles and identity

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/keys/bundle.rs` | `Token`, `generate`, `hash`, `matches`, `parse`, `Bundle`, `write`, `read`, `create_and_fill` | a credential is 32 random bytes printed as `KLATCH-CRED-` plus Base32; the store keeps only `SHA-256("klatch credential v1" followed by the token)`; `matches` compares hashes in constant time; a bundle file is written with mode 0600 (`create_and_fill` removes the file it created when the write fails, #2375) and read only if no group or other bit is set; key text is parsed byte-wise, so a sign or a non-hex digit is not a key (#2371) | read in code |
| `proto/klatch/src/gateway/gateway/workers.rs` | `check_credential`, `verify_credential`, `end_credential`, `admin_revoke_credential` | a token verifies only if the member's stored hash matches, it is not revoked and the current time is before expiry; the refusal text is the same for an unknown member and a wrong token; the verified principal is bound to the hash of the token it proved (bound_to in domain/model.rs, #2344), and `end_credential` does nothing for a session whose own was replaced, so it cannot end the new one | read in code |
| `proto/klatch/src/gateway/gateway/roles.rs` | `check_credential_live`, `check_credential`, `credential_replaced`, `check_not_replaced`, `replaced` | every request from a verified principal re-checks that its credential has not ended (revoked, expired, or replaced by a reissue, which writes the same member row, #2344) and renews the idle window; `check_credential` is the same read without the renewal, used by the tick that ends an idle session whose credential ended (#2502) | read in code |
| `proto/klatch/src/store/sqlite/credentials.rs` | `is_live` | a stored credential stands only if not revoked and its expiry is in the future; renewal is bounded by the idle timeout and the cap | read in code |
| `proto/klatch/src/worker.rs` | `issue_all`, `issue_one` | `klatch worker issue` makes the credential and writes the bundle (the launcher path; that the bundle write is not covered by the proof prompt is taken from SECURITY.md, #1282) | read in code |
| `proto/klatch/src/store/ids.rs` | `random_bits` | 80 random bits for ids from getrandom, with no weaker fallback | read in code |
| `proto/klatch/src/gateway/gateway/tripwire.rs` | `canary_token` | 128 random bits for a canary credential-shaped token | read in code |
| `proto/klatch/src/codex/hooks.rs` | `trust_hash` | the SHA-256 Codex records for a hook, computed to detect a changed hook; not a klatch security boundary | read in code |

### F. Local transports: peers and bind rules

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/session/policy.rs` | `is_loopback`, `check_bind`, `check_mutual_tls_bind`, `check_peer` | a plaintext listener binds only loopback and only with a token requirement; a mutual TLS listener needs a client CA and an explicit allowance to leave loopback; an anonymous peer is refused on every transport; TLS and ssh peers must have a verified chain or host key | read in code |
| `proto/klatch-server/src/loopback.rs` | `check_loopback`, `bind_loopback`, `bind_mutual_tls` | the loopback listener refuses a non-loopback address before anything listens | read in code |
| `proto/klatch-server/src/daemon_peer.rs` | `peer_cred` | the Unix socket peer's user id through SO_PEERCRED on Linux and getpeereid on macOS | read in code |
| `proto/klatch-server/src/daemon.rs` | `admit` | the daemon calls the peer check (peer_cred) in `admit` and checks the peer's user id before it serves a connection and closes another user's | read in code |

### G. TLS and mutual TLS, certificate revocation, webhook and WebSocket (klatch-server, experimental and unreviewed by the project's own statement)

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch-server/src/tls.rs` | `build_config_at`, `build_config_states` | builds the rustls server configuration with the ring provider, the default protocol versions (TLS 1.2 and 1.3), a mandatory client certificate verifier from the operator's CA file, optional CRLs with expiry enforced and unknown status allowed, and no session cache or ticket; at a reload `build_config_states` also refuses a CRL file that goes backwards from the CRL in force (older thisUpdate, fewer revoked certificates, a dropped issuer; #2254) | read in code |
| `proto/klatch-server/src/tls_bridge.rs` | `bridge` | moves bytes between the rustls server connection and the application with stall limits and a close notify | read in code |
| `proto/klatch-server/src/tls_crl.rs` | `read_crls_at`, `check_file_meta`, `open_without_following`, `read_bounded`, `rollback`, `states_of` | reads the CRL file without following a symlink, refuses a file owned by another user, bounds its size and checks issuer subjects and times; `rollback` compares each issuer's thisUpdate and revoked count with the CRL in force at a reload | read in code |
| `proto/klatch-server/src/crl_sig.rs` | `check` | verifies the signature of each CRL against the listed issuer's key with ring, so a forged CRL stops the server at start | read in code |
| `proto/klatch-server/src/webhook.rs` | `signature_digest`, `verify_signature` | HMAC-SHA-256 over the raw body compared in constant time with `X-Hub-Signature-256`; no secret is a startup error; the secret comes from a 0600 file or a named environment variable | read in code |
| `proto/klatch-server/src/wire_ws.rs` | `accept_key` | the WebSocket upgrade answer uses ring's SHA-1 for legacy use as RFC 6455 requires; it protects nothing | read in code |

## Seats, delivery tracking, questions and the wake paths

Added to main between 2026-12-05 and 2026-12-14. None of this calls a crypto library (the document test's crypto scan
would have caught it); these are authorization and state surfaces, and the reviewer is asked whether they widen what a
local, same-user caller can do. The code now has store schema 62 (VERSIONING.md): schema 62 added the `overlap_notes` table (member names and the claimed path a holder is to be told about, #3062), schema 61 added the `ask_claimants` and `ask_claim_cutoffs` tables (who claimed each ask, member names and ask numbers, #3253), schema 52 added the `seats` table (#2811),
schema 53 the `delivery_attempts` table (#2815), store schema 54 the `store_generation` counter (#2868, a count of
administrative acts that is also kept in a `.gen` file beside the key, so a store file with a lower count than that one is refused; SECURITY.md lists the older copies this does not catch) store schema 55 the `seats.forward` column (#2771, the unread count of a released dynamic seat, shown to its parent once) and store schema 56 the `claims_seen.claim` column (#2973, which claim a member was shown, a row id and no text) and store schema 57 the `pr_claims` table (#3248, the claimant, path, claim reason and time of claims on `pr:N`, kept after the claim ends; the reason has passed the same checks as a live claim's) and store schema 58 the `hook_runs.in_turn_secs`, `between_secs` and `latest` columns (#3071, seconds between a member's hooks and which hook ran last; numbers only, no tool text); and store schema 59 the `stats_credentials` table (#3067, a read-only credential for the counts of listed rooms: design item 3067-stats-scope; a reviewer should check that no member check accepts its token); and store schema 60 the `settled_words` table (#2973, room, message and ask numbers of ended asks, no text); all are in `proto/klatch/src/store/sqlite/schema.rs`. The design
records are design item 645, design item 639,
design item 634 and design item 617 (taken from them, with the
owner answers of 2026-12-13 in the ticket comments of #2771, #2769 and #2767).

### H1. Seats: takeover and the epoch fence (#2771, first slice, PR #2811; the ticket stays open)

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/domain/seat.rs` | `settle`, `holder_alive`, `SEAT_LEASE_SECS`, `RULE_SUPERSEDED`, `RULE_HELD`, `RULE_CREDENTIAL`, `ClaimMode`, `SeatClaim` | the pure rule for a claim: no seat creates it at epoch 1; the same session holding it changes nothing; a seat whose policy is the word credential refuses a claim that did not prove the credential (`seat-credential`), even when the seat is unheld; a holder seen within 120 seconds is alive and a claim that is not an explicit takeover is refused (`seat-superseded` for a session that had acted under the name, `seat-held` for a newcomer); otherwise the claim takes the seat and the epoch goes up by one | read in code |
| `proto/klatch/src/store/sqlite/seats.rs` | `do_claim_seat`, `do_seat_superseded_by`, `do_release_seat` | settles a claim in one immediate write transaction with its audit row (`seat-claim`, `seat-takeover`, `seat-refused` plus a refusal row, `seat-release`, `seat-late-end`); the takeover policy is decided only when the seat is created (credential if a credentials row exists for the name at that moment, else same-user), so a credential issued later does not change an existing seat; only the holder releases, and any other session's end is recorded as itself and changes nothing | read in code |
| `proto/klatch/src/member/seat.rs` | `at_hook`, `claim_cmd`, `run_claim`, `proves_credential`, `opted_out` | at a hook a typed KLATCH_NAME claims the seat (first hook), keeps the lease (later hooks), is refused when it lost the seat, and a late SessionEnd of a displaced session ends only its own record; `klatch seat claim NAME [--takeover] [--session ID]` takes the session from `--session` or from the coding session found above the process; `proves_credential` is true only when KLATCH_IDENTITY_FILE is a bundle for exactly that name and its credential is live; KLATCH_SEAT=ephemeral skips the whole mechanism | read in code |
| `proto/klatch/src/member/identity.rs` | `identify` | calls at_hook (in `member/seat.rs`) only for a hook call that carries a typed name and a session id from the hook input; a call that is not a hook is not checked against the seat | read in code |
| `proto/klatch/src/store/sqlite/schema.rs` | the seats table | the table: name, kind, holder session, epoch, takeover policy, parent, created, released, seen | read in code |

What the first slice does and does not do (read in code; the second point is also the builder's own note in the #2771
ticket comment of 2026-12-13): the holder is a session id string, taken from the harness hook input or from `--session`,
and nothing authenticates that string; the fence refuses a displaced session at its next hook, and the store method
`seat_superseded_by` has no caller outside tests, so a post made through the command line by a displaced session is not
fenced; a crashed holder blocks a plain claim for up to 120 seconds (`--takeover` overrides). Seat kinds other than
`persistent`, the board and `who` display, and dynamic seats are not built yet. The decided trust model (taken from the
design item and the ticket): a seat name is not authority and never lowers a check; the default takeover policy for a seat
with no credential is the same local user; a credentialed seat needs its credential; every takeover is audited.

### H2. Internal delivery tracking and the retry ladder (#2769, first slice, PR #2815)

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/domain/delivery.rs` | `track_kind`, `next_step`, `fold`, `RETRY_RUNG_SECS`, `TRACK_EXPIRY_SECS`, `WAKE_SPACING_SECS`, `resolution_line`, `still_unread_line`, `AttemptRow` | the pure part: which message is tracked for which recipient (a direct message, a question addressed to the recipient, a reply to the recipient's ask, an `@name` mention; never the sender, never chatter), the ladder at 120, 360 and 900 seconds with a closing row, and two fixed-template lines built from a validated name and a number | read in code |
| `proto/klatch/src/gateway/gateway/delivery_retry.rs` | `retry_due`, `retry_due_with`, `retry_message`, `delivery_lines`, `WakePort`, `path_of` | runs from any hook and from the wake watcher's loop at most every 10 seconds; looks at recent tracked messages, writes the attempt row first so a rung falls due once, then moves the recipient's wake cursor back through the `WakePort`; it takes no principal and acts for no caller; a harness whose idle session nothing can wake resolves at the first check | read in code |
| `proto/klatch/src/store/sqlite/delivery.rs` | `do_record_attempt`, `do_rewind_wake`, `do_untold_attempts`, `do_mark_attempt_told` | the attempts table rows (room, number, recipient, attempt, time, path, outcome, told: names, numbers and fixed words, never message text); `do_rewind_wake` only moves a wake cursor backwards (an SQL MIN) | read in code |
| `proto/klatch/src/gateway/gateway/tests/zero_trust/delivery_view.rs` | the lists of that test | the zero-trust classification lists both as taking no principal, with the reason | read in code |

Receipts are internal: the owner decision of 2026-12-13 (taken from #2769) is that delivered and read tracking drives
retries and is not shown to the sender except as one fixed line at the end of the ladder. The reviewer should still
look at that line (`resolution_line`): after 15 minutes it tells the sender the recipient "did not act on it" or "has no
way to be woken while idle", which is a coarse signal about the recipient's state.

### H3. Questions apart from asks, and promotion (#2767, PR #2810)

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/domain/questions.rs` | `open_questions`, `promoted_from`, `parse_question`, `QUESTION_PREFIX`, `OpenQuestion`, `may_promote` | a question is a post whose body starts `question:`; an answer is `answer to #N:` from someone other than the asker, a close is `closed #N` from the asker; a question is promoted by the first later ask ending `(from question #N)` from the asker or the addressee; all of it is folded from message bodies and senders at read time, with no stored state | read in code |
| `proto/klatch/src/commands/questions.rs` | `question`, `promotion_text`, `answer_question` | refuses promotion by anyone but the asker or the addressee, refuses a second promotion and an answer from the asker; the checks compare the caller's member name with the recorded sender | read in code |

The authorization of a promotion is only as strong as the sender name on the question and on the promoting ask, which is
the same member-name strength stated in SECURITY.md "What is not protected" (a name is as strong as the process that typed
it unless the member holds a key bundle). It adds no new credential or key.

### H4. Wake and channel paths (#2772, #2324, #2784, #676)

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/harness/wake_default.rs` | `wake_row`, `WakePath`, `WakeRow` | the wake path per harness: Claude Code uses the wake watcher by default while channels are in beta, with the sync hooks as the fallback; Codex and unknown harnesses have no idle wake | read in code |
| `proto/klatch-server/src/channel.rs` | `Live`, `DATA_NOTICE` | the channel push carries a count, a sequence number and the newest sender's name, and the unread messages themselves (#3180): the newest five, each with its sender and sequence number, up to `MESSAGE_BUDGET_CHARS` (1500) characters of text in all, a longer one cut with a pointer to klatch_read; the text goes through the hook digest's body_flat function, so control characters are replaced and bidirectional, zero-width and tag characters are shown as escapes (#2855), and the data notice ends the push; selection is the member's own wake rule (`Gateway::wake_summary`), so the view, mute and cursor rules apply | read in code |
| `proto/klatch/src/member/mod.rs` | `wake_pointer` | the wake pointer shown to an idle session; ends with the data notice a test pins against `channel.rs` | read in code |

No new network listener was added by these (the channel server runs over standard input and output, taken from the
header of `proto/klatch-server/src/channel.rs`); the guard `proto/klatch-server/tests/no_network.rs` still scans the server
sources.

## Tests that cover tamper, wrong key, rotation, downgrade, replay and fuzzing

Names are the function names; run any with `cargo test -p klatch <name>` (or `-p klatch-server`). A row names the tests
in the file of that row. The document test checks each name is defined in its file.

### Tamper (a changed byte, page, archive, bundle or sealed body)

| File | Tests | Basis |
|---|---|---|
| `proto/klatch/src/store/sqlite/tests/encryption.rs` | `a_flipped_byte_in_a_page_is_detected_not_read_as_data`, `the_file_and_its_wal_contain_no_plaintext_of_any_kind`, `a_moved_or_altered_sealed_body_is_not_shown_as_a_message`, `a_sealed_label_is_stored_as_ciphertext_even_to_someone_who_can_open_the_database` | read in code |
| `proto/klatch/tests/crypto.rs` | `a_sealed_value_with_any_one_bit_flipped_does_not_open`, `a_sealed_value_cut_short_or_extended_does_not_open`, `changed_sealed_text_does_not_open_to_anything_else`, `any_one_bit_flipped_in_a_key_bundle_is_refused_or_reads_as_a_different_bundle`, `a_bit_flipped_anywhere_in_an_archive_file_is_never_restored_as_data`, `an_archive_file_holds_no_plaintext_and_opens_only_under_its_key` | read in code |
| `proto/klatch/src/store/sqlite/tests/archive_files.rs` | `a_tampered_archive_is_reported_damaged`, `a_plaintext_database_among_the_archives_is_reported_as_unencrypted` | read in code |
| `proto/klatch/src/store/encrypt/tests.rs` | `a_copy_with_a_damaged_page_is_refused_on_that_alone` | read in code |
| `proto/klatch/src/store/sqlite/tests/label_keys.rs` | `a_converted_body_is_bound_to_its_message_so_a_moved_one_does_not_open` | read in code |
| `proto/klatch/src/proof/tests.rs` | `a_damaged_failure_count_reads_as_locked_not_as_free`, `a_damaged_verifier_lets_nobody_in`, `a_row_with_upper_case_hex_is_corrupt_and_never_proves` | read in code |
| `proto/klatch-server/src/webhook_tests.rs` | `a_missing_wrong_or_malformed_signature_does_not_verify`, `signature_digest_matches_rfc_4231`, `the_github_documented_signature_verifies` | read in code |

### Wrong key

| File | Tests | Basis |
|---|---|---|
| `proto/klatch/src/store/sqlite/tests/encryption.rs` | `a_wrong_key_is_refused_with_a_clear_message_and_changes_nothing`, `opening_the_encrypted_file_without_any_key_reads_nothing`, `two_stores_with_different_keys_do_not_share_data_or_failures` | read in code |
| `proto/klatch/src/store/sqlite/tests/read_only_probes.rs` | `a_wrong_key_is_an_error_not_an_answer` | read in code |
| `proto/klatch/src/keys/sealed.rs` | `a_wrong_key_a_wrong_context_and_a_changed_byte_all_fail_the_same_way` | read in code |
| `proto/klatch/tests/crypto.rs` | `a_sealed_value_does_not_open_under_another_key_or_another_context` | read in code |
| `proto/klatch/tests/encrypted.rs` | `an_encrypted_store_whose_key_is_gone_is_refused_and_no_new_key_is_made`, `the_key_never_appears_in_any_output` | read in code |
| `proto/klatch/src/store/sqlite/tests/archive_rekey.rs` | `an_archive_that_opens_with_neither_key_stops_the_rekey_before_anything_changes` | read in code |
| `proto/klatch/src/gateway/gateway/tests/worker_credentials.rs` | `a_wrong_token_an_unknown_member_a_revoked_and_an_expired_credential_are_all_refused` | read in code |
| `proto/klatch/tests/admin_proof.rs` | `three_wrong_passphrases_lock_even_the_right_one_out_for_a_while`, `an_agent_with_a_pseudo_terminal_and_a_wrong_passphrase_is_refused_for_every_admin_command` | read in code |

### Rotation and revocation

| File | Tests | Basis |
|---|---|---|
| `proto/klatch/src/store/sqlite/tests/encryption.rs` | `rekeying_moves_the_store_to_a_new_key_and_the_old_key_stops_working`, `a_store_keeps_working_for_other_connections_after_a_rekey` | read in code |
| `proto/klatch/src/member/custody/survivor_tests.rs` | `a_rotation_that_died_after_the_store_was_rekeyed_is_finished_by_the_next_open`, `rotating_again_after_a_crash_before_the_store_was_rekeyed_reuses_the_stored_second_key`, `a_second_key_equal_to_the_current_one_is_not_rotated_to_again` | read in code |
| `proto/klatch/src/member/custody/tests.rs` | `rotating_the_key_moves_the_archives_to_the_new_key_so_they_still_restore`, `rotating_with_an_archive_that_does_not_open_refuses_and_changes_nothing` | read in code |
| `proto/klatch/src/member/custody/label_rotation_tests.rs` | `rotating_a_label_key_moves_every_message_and_the_archive_and_the_old_key_opens_none`, `rotating_one_label_leaves_another_sealed_label_alone` | read in code |
| `proto/klatch/src/member/custody/label_recovery_tests.rs` | `a_code_that_opens_nothing_of_the_label_is_refused_and_the_right_one_is_stored`, `a_sealed_label_with_nothing_sealed_takes_no_code_and_says_how_to_make_a_key` | read in code |
| `proto/klatch/src/store/sqlite/tests/archive_rekey.rs` | `rekeying_moves_every_archive_to_the_new_key_and_keeps_its_messages`, `a_rekey_that_died_half_way_leaves_every_file_under_one_of_the_two_keys_and_can_be_repeated` | read in code |
| `proto/klatch/src/keys/source.rs` | `rotating_replaces_the_key_and_revoking_removes_it` | read in code |
| `proto/klatch/src/gateway/gateway/tests/worker_credentials.rs` | `a_verified_principal_is_refused_on_the_next_request_once_its_credential_expires`, `a_verified_principal_is_refused_on_the_next_request_once_its_credential_is_revoked` | read in code |
| `proto/klatch/src/store/sqlite/tests/credentials.rs` | `a_revoked_expired_unknown_or_legacy_credential_is_never_renewed`, `a_member_with_a_live_credential_cannot_be_issued_another_until_it_is_revoked_or_expires` | read in code |
| `proto/klatch-server/tests/wire/mcp_http.rs` | `a_revoked_credential_is_refused_on_the_next_request` | read in code |
| `proto/klatch-server/tests/tls/ws_caps.rs` | `a_request_on_a_socket_whose_credential_was_revoked_is_refused_and_the_socket_is_closed_1008` | read in code |
| `proto/klatch-server/tests/tls/tls_crl.rs` | `a_revoked_client_certificate_is_refused_at_the_handshake_and_an_unlisted_one_connects` | read in code |
| `proto/klatch/src/admin/command_tests.rs` | `rotate_key_changes_the_key_and_moves_the_archives_to_it`, `rotate_label_key_moves_the_messages_audits_it_and_says_what_to_do_next` | read in code |

### Downgrade (an older or weaker format, a plaintext file, a missing check)

| File | Tests | Basis |
|---|---|---|
| `proto/klatch/src/keys/sealed.rs` | `something_that_is_not_a_value_or_is_of_another_version_is_refused_not_guessed` | read in code |
| `proto/klatch/src/store/sqlite/tests/encryption.rs` | `a_plaintext_file_is_refused_by_open_and_left_untouched`, `a_store_written_by_a_newer_klatch_is_refused_not_guessed_at`, `the_store_says_it_is_built_with_sqlcipher_and_refuses_otherwise` | read in code |
| `proto/klatch/src/store/sqlite/tests/plaintext.rs` | `a_release_database_is_converted_and_its_data_survives`, `a_backup_made_under_another_key_or_damaged_is_refused_and_changes_nothing`, `a_write_an_old_binary_was_told_succeeded_is_never_lost_to_the_conversion` | read in code |
| `proto/klatch/tests/encrypted.rs` | `a_plaintext_database_with_no_consent_is_refused_untouched_and_no_key_is_made` | read in code |
| `proto/klatch/tests/encrypted.rs` | `a_plaintext_database_from_an_earlier_release_is_converted_with_consent_after_a_backup` | read in code |
| `proto/klatch/src/session/policy.rs` | `a_downgrade_to_a_weaker_proof_is_refused`, `a_plaintext_listener_off_loopback_never_starts_whatever_else_is_set`, `plaintext_off_loopback_stays_refused_whatever_the_tls_allowance_is` | read in code |
| `proto/klatch/src/proof/tests.rs` | `a_verifier_of_weaker_cost_is_rewritten_at_the_next_success` | read in code |
| `proto/klatch-server/tests/tls/tls_listener.rs` | `there_is_no_option_to_skip_verification_or_serve_clients_without_a_certificate`, `plaintext_http_off_loopback_is_still_refused`, `a_client_without_a_certificate_is_refused_at_the_handshake` | read in code |
| `proto/klatch-server/tests/tls/tls_wire.rs` | `behind_a_valid_certificate_every_route_still_needs_a_live_credential_for_the_member_named` | read in code |
| `proto/klatch-server/tests/tls/ws_wire.rs` | `over_tls_no_certificate_another_ca_an_expired_one_and_plaintext_never_reach_the_upgrade` | read in code |

### Replay

Be precise about what exists. A credential is a bearer token: it can be replayed by anyone who holds it until it
expires or is revoked, by design, and there is no per-message nonce or signature on the local transports (ticket #2289
records the decision). #2267 added tests that resend a recorded request or exchange, per transport and proof. Replay
tests that exist:

| File | Tests | Basis |
|---|---|---|
| `proto/klatch-server/tests/wire/mcp_http.rs` | `a_recorded_post_resent_after_its_credential_is_revoked_is_refused_and_posts_nothing`, `a_recorded_post_resent_after_its_credential_expired_is_refused_and_posts_nothing`, `a_recorded_request_resent_while_its_credential_is_live_is_answered_again_and_only_the_flood_rule_stops_a_post` | read in code |
| `proto/klatch-server/tests/wire/client_socket.rs` | `a_recorded_exchange_replayed_after_its_credential_is_revoked_is_refused_and_posts_nothing`, `a_recorded_exchange_replayed_after_its_credential_expired_is_refused_and_posts_nothing`, `a_recorded_exchange_replayed_while_its_credential_is_live_is_accepted_again` | read in code |
| `proto/klatch/tests/replay_stdio.rs` | `a_recording_fed_to_a_process_with_a_revoked_bundle_is_refused_and_posts_nothing`, `a_recording_fed_to_a_process_with_an_expired_bundle_is_refused_and_posts_nothing`, `a_recording_fed_to_a_process_of_another_identity_acts_as_that_identity_never_as_the_worker`, `a_recording_fed_to_a_process_with_a_live_bundle_is_taken_again_a_fact_and_not_a_defence` | read in code |
| `proto/klatch-server/tests/tls/tls_replay.rs` | `a_recorded_mutual_tls_session_sent_again_to_the_listener_does_nothing`, `a_client_that_would_resume_or_send_early_data_still_gets_a_full_handshake` | read in code |
| `proto/klatch/src/proof/tests.rs` | `another_process_does_not_share_the_unlock`, `an_unlock_earned_before_a_change_of_passphrase_is_void` | read in code |
| `proto/klatch/tests/admin_proof.rs` | `the_passphrase_in_the_environment_an_argument_or_a_pipe_is_never_read`, `three_wrong_passphrases_lock_even_the_right_one_out_for_a_while` | read in code |
| `proto/klatch/tests/admin_proof_passphrase.rs` | `the_shell_asks_once_and_a_second_process_still_asks`, `changing_the_passphrase_needs_the_old_one_and_then_only_the_new_one_works` | read in code |
| `proto/klatch-server/src/webhook_intake_tests.rs` | `a_replayed_signed_body_with_a_fresh_delivery_id_is_dropped`, `the_same_body_under_another_event_name_is_not_a_replay`, `an_unsigned_repeat_does_not_poison_the_delivery_cache` | read in code |
| `proto/klatch/tests/model_replay.rs` | `model_traces_replay_against_the_real_gateway` | read in code |

Since the first pack, a credential that is replaced by a reissue ends the session that proved the old one (#2344), and an idle WebSocket or event stream whose credential ended is closed on a tick (#2502); the tests are in the section "Added since 2026-12-05" above. Neither adds a nonce, so the paragraph below stands.

Not refused, and said so in SECURITY.md: a recorded request while its credential is live is accepted again (an identical
post inside 60 seconds is stopped only by the flood rule, which is not replay protection). Not covered by any test:
replay on WebSocket and event streams, on a forwarded ssh session, inside a live TLS connection by a holder of its keys,
and of the unlock window within one `klatch admin shell`.

The last row replays model traces of the claim protocol against the real gateway; it is a model-conformance test,
not an attacker replay test, and is listed so the reviewer does not mistake the word.

### Added since 2026-12-05 (replaced credentials, seats, delivery, questions, restore, key files)

| File | Tests | Basis |
|---|---|---|
| `proto/klatch/src/gateway/gateway/tests/credential_binding.rs` | `a_session_of_a_replaced_credential_is_refused_by_every_guarded_operation`, `a_reissue_in_the_same_second_still_replaces_the_credential`, `a_request_of_a_replaced_session_renews_nothing_of_the_new_credential`, `the_end_of_a_replaced_session_does_not_touch_what_the_new_one_holds` | read in code |
| `proto/klatch-server/tests/tls/session_reissue.rs` | `an_idle_unsubscribed_websocket_is_refused_and_closed_after_a_revoke_and_reissue`, `a_subscribed_websocket_receives_nothing_posted_after_a_revoke_and_reissue`, `an_event_stream_is_refused_and_receives_nothing_after_a_revoke_and_reissue` | read in code |
| `proto/klatch-server/tests/tls/session_idle_end.rs` | `an_idle_websocket_is_closed_on_a_revoke_and_its_slot_is_free`, `an_idle_websocket_whose_credential_is_still_valid_is_not_closed`, `an_idle_event_stream_ends_on_a_revoke_and_its_slot_is_free` | read in code |
| `proto/klatch/src/session/tests/credential_look.rs` | `an_idle_session_ends_with_a_refusal_when_its_credential_ended_however_it_ended`, `a_credential_that_is_still_valid_is_never_ended_and_is_looked_at_once_per_period` | read in code |
| `proto/klatch/src/domain/seat.rs` | `a_free_name_is_created_at_epoch_one`, `a_live_holder_refuses_a_plain_claim_and_is_named`, `a_dead_or_absent_holder_is_displaced_and_the_epoch_goes_up`, `takeover_displaces_a_live_holder`, `a_credentialed_seat_needs_its_credential_even_when_unheld` | read in code |
| `proto/klatch/src/store/sqlite/tests/seats.rs` | `a_second_claim_on_a_live_holder_is_refused_names_it_and_is_audited`, `takeover_bumps_the_epoch_and_fences_the_displaced_session`, `a_dead_holder_is_displaced_without_takeover_and_a_credentialed_seat_needs_its_credential`, `only_the_holder_releases_and_the_seat_stays_unheld` | read in code |
| `proto/klatch/tests/seat_model.rs` | `a_typed_name_is_a_seat_the_second_session_is_refused_and_a_takeover_fences_the_first`, `the_ephemeral_opt_out_keeps_a_typed_name_shared_as_before` | read in code |
| `proto/klatch/src/member/seat.rs` | `a_displaced_session_is_refused_as_superseded_at_its_next_hook`, `a_late_session_end_of_a_displaced_session_only_records_itself`, `a_credentialed_seat_refuses_a_takeover_without_its_credential` | read in code |
| `proto/klatch/src/domain/delivery_tests.rs` | `the_ladder_is_fixed_at_two_six_and_fifteen_minutes`, `a_read_message_ends_the_tracking_at_once_whatever_the_age`, `chatter_a_topic_question_a_reply_to_someone_elses_ask_and_your_own_post_are_not` | read in code |
| `proto/klatch/src/store/sqlite/tests/delivery.rs` | `a_rung_is_written_once_however_many_checks_run`, `a_third_member_is_told_nothing_of_a_dm`, `the_wait_cursor_is_kept_apart_from_the_wake_cursor_and_a_rewind_only_goes_back` | read in code |
| `proto/klatch/src/gateway/gateway/tests/delivery_retry.rs` | `an_idle_watcher_member_gets_three_rewakes_at_the_due_times_and_the_sender_one_line`, `a_codex_member_gets_no_wake_and_the_sender_hears_at_two_minutes`, `old_mail_from_before_the_first_run_is_not_tracked` | read in code |
| `proto/klatch/tests/question.rs` | `the_asker_cannot_answer_its_own_question_and_the_asker_closes_it`, `the_addressee_may_promote_but_a_bystander_may_not`, `promotion_without_text_uses_the_question_and_needs_an_open_question` | read in code |
| `proto/klatch-server/tests/local/channel_stdio.rs` | `a_post_by_another_member_is_one_notification_with_ids_and_a_short_text_shown_whole`, `a_muted_room_announces_only_what_mentions_the_member` | read in code |
| `proto/klatch/tests/admin_restore_no_store.rs` | `restore_on_an_empty_machine_installs_the_store_and_the_key_together`, `a_wrong_code_on_an_empty_machine_is_counted_and_installs_nothing`, `recover_with_no_store_does_not_call_the_code_wrong_or_count_it` | read in code |
| `proto/klatch/src/store/encrypt/restore_damaged_tests.rs` | `a_damaged_store_is_replaced_and_kept_byte_for_byte`, `a_store_under_another_key_is_kept_whole_and_still_opens_with_it`, `a_plaintext_database_at_the_store_path_is_still_refused_untouched` | read in code |
| `proto/klatch/src/store/encrypt/restore_crash_tests.rs` | `a_restore_that_dies_before_the_swap_leaves_the_store_at_its_name`, `the_copy_is_flushed_before_the_rename_and_the_directory_after` | read in code |
| `proto/klatch/src/keys/source.rs` | `with_other_finds_a_key_that_only_the_other_source_holds`, `with_other_does_not_copy_a_found_key_into_the_primary` | read in code |
| `proto/klatch/src/keys/file.rs` | `a_key_file_that_is_a_symbolic_link_is_refused_even_when_it_points_at_a_good_key`, `the_mode_is_judged_on_the_open_descriptor_not_the_path_it_came_from`, `replacing_a_key_leaves_no_temporary_file_and_deleting_removes_it` | read in code |
| `proto/klatch/src/keys/bundle.rs` | `a_failed_fill_removes_the_file_this_call_created`, `a_bundle_with_plus_signed_key_text_is_refused` | read in code |

### Fuzzing, properties and bounded proofs

| File | Tests | Basis |
|---|---|---|
| `proto/klatch/fuzz/fuzz_targets/decode.rs` | the libFuzzer target of the wire decoders, run by hand | read in code |
| `proto/klatch/tests/protocol_fuzz.rs` | `mutated_frames_never_panic_either_decoder`, `a_stream_of_garbage_ends_and_yields_no_more_frames_than_lines`, `deeply_nested_and_huge_values_are_refused_without_exhausting_the_stack`, `every_prefix_of_every_fixture_line_decodes_or_errors_but_never_panics` | read in code |
| `proto/klatch/tests/session_hostile.rs` | `garbage_between_valid_requests_never_stops_the_session`, `input_that_is_only_garbage_ends_with_the_end_of_input` | read in code |
| `proto/klatch/tests/crypto.rs` | `xchacha20_poly1305_gives_the_published_answer`, `sha256_gives_the_published_answers`, `a_pinned_sealed_value_still_opens_and_a_new_one_has_the_same_layout`, `the_recovery_code_of_a_pinned_key_is_the_pinned_code`, `the_sqlcipher_key_of_a_pinned_key_is_the_pinned_pragma`, `a_pinned_credential_hashes_and_prints_as_pinned`, `sealing_then_opening_gives_back_what_was_sealed` | read in code |
| `proto/klatch/src/kani_proofs/key_proofs.rs` | `an_unknown_version_or_algorithm_is_refused_before_decryption`, `a_blob_is_protected_only_with_the_full_header_and_the_magic`, `a_framed_key_round_trips_and_a_changed_check_byte_is_caught` | read in code |
| `proto/klatch/src/kani_proofs/labels.rs` | `dominance_is_reflexive_total_and_antisymmetric_and_fails_closed`, `dominance_is_transitive` | read in code |
| `proto/klatch/tests/no_plaintext.rs` | `the_store_directory_holds_no_plaintext_after_every_kind_of_call`, `no_temporary_file_is_left_or_holds_the_text`, `a_panic_prints_a_generic_line_and_never_the_message_it_carried` | read in code |
| `proto/klatch/tests/linux_keyring.rs` | `the_secret_never_appears_in_any_command_line`, `an_item_of_the_wrong_size_is_refused_not_used`, `the_binary_keeps_its_key_in_the_keyring_and_writes_no_key_file` | read in code |

What these are and are not (taken from `CONTRIBUTING.md` and `proto/klatch/tests/crypto.rs`): the property tests use
Hegel and a pass means no counterexample in the cases tried; the pinned vectors come from published sources and from
`proto/klatch/tests/crypto-vectors.py`, a separate implementation; the Kani harnesses are bounded proofs run by hand
(`proto/scripts/kani`, RESEARCH-NOTES section 52), never run in CI; the fuzz target is run by hand with nightly Rust
and was not run continuously. `proto/MUTANTS-RESULTS.md` records mutation testing of some of the code. The telemetry and
network scan tests (`proto/klatch/tests/no_telemetry.rs`, `proto/klatch-server/tests/no_network.rs`,
`proto/klatch-server/tests/route_audit.rs`) are tripwires over source text, not proofs, by their own headers.

## Known open limits

The owner decisions below are taken from the tickets and `SECURITY.md`. The first pack read them on 2026-12-05; the
state of every ticket named here was read again through the GitHub API on 2026-12-14 (the state is in the last column). Every row of this table is taken from tickets and `SECURITY.md`, not from the code, except where it says it was read in a file.

| Ticket | Limit | Owner decision recorded |
|---|---|---|
| #371 | The macOS key is readable by any program of the same user (a 0600 file now; the Keychain item is legacy and allow-all). Binding the item to a signed binary waits for signed releases (#424) | 2026-11-21: a hostile same-account agent is not in the threat model for now. 2026-12-04: Q1 a hostile same-account process is not in the threat model for the first public release; Q2 signing is decided with #424. Closed 2026-12-05 as not planned, an accepted limit stated in SECURITY.md (PR #2294); #424 stays open |
| #1261 | A same-user process that opens the store with the key can rewrite the admin verifier and failure counter | 2026-12-04: documented known limit; Linux spike #2199 found no daemonless mechanism that holds; macOS spike #2198 needs a signed helper. Closed 2026-12-05 as not planned, an accepted limit |
| #1581 | A change made by SQL on the open store to the admin rows is not audited | 2026-11-25: wait for a key place and build a MAC then, no trigger now; blocked on the same spikes. Closed 2026-12-05 as not planned, an accepted limit |
| #2198 | Spike: an unsigned or Apple-Development-signed CLI binary cannot create a user-presence Keychain item (-34018); a legacy trusted-app prompt did appear per read, which is a gate on the human and not on an agent that can drive the UI | result 2026-12-04, correction 2026-12-05; closed 2026-12-05 as not planned, with the limit stated in SECURITY.md |
| #2219 | KeePassXC as the Secret Service provider raises an Access Request on every key read; a headless hook cannot answer it, so klatch waits about 10 seconds and then falls back to the key file; a locked database fails closed (fix in PR #2236) | 2026-12-05: documented as a known limit (SECURITY.md Keys, PR #2241), no code change; measured in a container, a real desktop is not verified. Still open on 2026-12-14 (the tickets #2236 and #2241 are closed); #563 (KWallet, KeePassXC, x86_64 and a graphical unlock untested) is open |
| #378 | Claim reasons, release notes and statuses are plain text inside the encrypted store | 2026-11-21: documented, not sealed. Closed |
| #318 | Admin proof by Keychain or OS user instead of the typed passphrase | 2026-12-05: closed as an accepted limit for the first release; reopen with #1061 or a signed-helper design |
| #2289 | Requests on stdio, the Unix socket and loopback HTTP carry no nonce, so a recorded request replays while its credential is live | decided 2026-12-05, confirmed 2026-12-06 (taken from the reminder in #167): the local transports accept the bearer-credential model; request binding (a per-connection nonce or an HMAC over the request) is to be reconsidered here, before any remote exposure. Closed 2026-12-06; the reconsideration is question 11 below |
| #2771 | Seats, first slice: the epoch fence covers hooks only (a post by a displaced session through the command line is not fenced); the holder id is an unauthenticated string; a crashed holder blocks a plain claim for 120 seconds; the default takeover policy is the same local user | owner answers 2026-12-13: a typed name is a persistent seat, the default takeover is the same local user, a credentialed seat needs its credential, every takeover is audited. The first slice is merged (#2811); the ticket stays open for the rest. Question 12 below |
| #2769 | Delivery tracking: first slice merged (#2815), the sender hears one fixed line at the end of the ladder | owner decision 2026-12-13: receipts are internal and not shown; the ticket is open for the rest |
| #2777, #2784, #2324 | Wake and channel paths: an idle session is not woken once its watcher times out; channel delivery as a first-class path; the default wake per harness | open on 2026-12-14; channels are in beta and the watcher is the default for Claude Code (read in `wake_default.rs`) |
| #2322, #2303 | Mutation-testing survivors in the key and store code (35 in `keys/`, some in `store`) | open on 2026-12-14 (taken from the ticket titles); `proto/MUTANTS-RESULTS.md` has changed since the first pack and was not re-read for this refresh |
| #2200 | Future: an external KMS as a key-source backend | open; decision Q7 of 2026-12-04 is no KMS in the first release |
| #2832, #2838 | Cryptographic inventory and agility, and the post-quantum epic | #2832 is open (the section is in SECURITY.md, PR #2842); #2833 closed 2026-12-14; #2834, #2835, #2836 and #2837 are open. Owner decision 2026-12-14: narrow scope, inventory and watching, no post-quantum code now. Question 13 below |
| #1061, #438, #424 | Remote exposure (refused until this review is done), the final SECURITY.md and advisory process, Apple Developer ID and notarization | all open on 2026-12-14 |

Other limits stated in `SECURITY.md` "What is not protected" and "Known limits of the source guards": the guard tests
read source text and cannot see macro output, `cfg_attr` paths or symbols resolved at run time; the admin passphrase
does not stop a relayed terminal; the default channel-safety screening is a coarse filter with a measured miss rate.
The key-custody design record is design item 326 in `DESIGN.md`.

## Out of scope

- **Remote transports.** TLS and mutual TLS exposure, an HTTPS front end, a reverse proxy, WebSocket, gRPC and exposing
  `klatch-server` to other machines are not part of the first release (decision #419, scope in `README.md`). The
  mutual TLS listener and the WebSocket route exist in the source, are off unless configured, and are described by
  `SECURITY.md` as unreviewed and unsupported. Section G above lists the code only so the reviewer can say whether it
  should ship at all. Remote exposure is ticket #1061, refused by the owner until this review is done (2026-12-03); the
  tunnel guide for interim reach is `clients/recipes/behind-a-tunnel.md`.
- A hostile process running as the same user (#371, #1261, #1581), per owner decision 2026-12-04, except that the
  reviewer may say the documented limit is stated honestly.
- Windows (unsupported), and the macOS binary signing and notarization question (#424).
- The channel-safety screening corpora and miss rates (SECURITY.md "Channel-safety screening"); a reviewer may read
  them, but they are a product-quality measure and not a security boundary.
- Third-party services: the opt-in hosted judge (`klatch judge run --hosted-judge`), GitHub, PyPI, npm and crates.io.
- The release signing and provenance path is described in `SECURITY.md` "Verifying a download" and
  `.github/workflows/release.yml`; reviewing the supply chain is optional and not asked of the reviewer.

## Build and run the tests

All commands are from `proto/` unless noted (taken from `CONTRIBUTING.md`; the declared minimum Rust is in
`proto/Cargo.toml`).

```
cargo build --workspace
cargo test -p klatch --test crypto                      # sealed values, recovery codes, pinned vectors
cargo test -p klatch --test encrypted
cargo test -p klatch --test wire protocol_fuzz::
cargo test -p klatch --test no_plaintext
cargo test -p klatch --lib encryption                    # the store tests named above run in the library
cargo test -p klatch --test identity seat_model::       # seats: takeover and the epoch fence (#2771)
cargo test -p klatch --test rooms question::            # questions and promotion (#2767)
cargo test -p klatch --test admin admin_restore_no_store::  # restore and recover on an empty machine (#2367)
cargo test -p klatch --test source security_md_crypto_inventory::  # SECURITY.md crypto table against Cargo.lock (#2832)
cargo test -p klatch --lib delivery_retry               # the retry ladder (#2769)
cargo test -p klatch-server --test tls tls_listener::
cargo test -p klatch-server --test tls session_reissue::      # sessions after revoke and reissue (#2344)
cargo test --workspace                                   # the whole suite
proto/scripts/gate                                       # from the repository root: what CI runs plus more
cargo +nightly fuzz run decode                           # from proto/klatch, by hand
proto/scripts/kani                                       # bounded proofs, by hand, installs Kani first
proto/linux-keys/run.sh                                  # Linux key custody in Docker
```

Other notes for the reviewer:

- CI is deliberately light (two jobs); the gate, fuzzing, Kani, the Linux key tests and mutation runs are by hand. The
  key custody tests of Linux run in containers (`.github/workflows/linux-keys.yml` is manual).
- Tests that need a real terminal use a pseudo-terminal harness; they run in the normal suite.
- Never point a test at a live key store or `~/.klatch`; the tests make their own temporary home and keys.
- Several crypto crates are optional dependencies behind features in `proto/klatch/Cargo.toml` (the default feature is `cli`); the reviewer should check which are on in the shipped archives. The Jev HTTPS client (`ureq` with the `rustls` ring provider and web PKI roots, built only with the `jev-http` feature) is the one path that reaches the public internet and is listed in the SECURITY.md inventory but not in the call-site tables above, because the document test skips the Jev directory.

## Questions for the reviewer

1. Is the SQLCipher keying correct and complete: a raw hex key through `PRAGMA key`, default cipher settings, no
   explicit KDF settings, `PRAGMA rekey` for rotation, `sqlcipher_export` for conversion, backup and archive rekey? Are
   there paths that open a database without `unlock`, or a mode (WAL, journal, temp files) where plaintext could land?
2. Is the sealed-label format sound: XChaCha20-Poly1305 with a random 192-bit nonce per value, the context as AAD
   (`klatch message <id> under <label> field <field>`), no key committing? Is a single static key per label with no
   rotation of the key inside a value acceptable, and is the label rotation procedure complete?
3. Is the key custody acceptable for a local-only release: a 0600 file (macOS), the Secret Service or a 0600 file
   (Linux), the 5 second legacy Keychain read (in process, through the `security-framework` crate), the `secret-tool` stdin protocol, the fallback to a key file after a
   hang, and the recovery code as an unauthenticated encoding of the key with a 2-byte check?
4. Is the admin passphrase design right: Argon2id at 19 MiB, 2 passes, 1 lane; the charge-before-check lockout per
   controlling terminal; the unlock window held only in memory; the recovery code standing in for the passphrase for
   `recover`, `restore` and `reset`; and the verifier living inside the store it protects (#1261)?
5. Are credentials sound: 256 bits from `getrandom`, a domain-separated SHA-256 stored, constant-time compare,
   idle timeout and cap, a renewal step, revocation checked live, and the same refusal text for unknown and wrong?
6. Is the local transport model acceptable: a Unix socket at 0600 with a peer uid check, loopback HTTP with a bearer
   token and no forwarded-header trust, stdio? Is plaintext loopback HTTP acceptable at all in the first release?
7. Should the experimental mutual TLS listener, the CRL handling and the WebSocket route ship in the first release at
   all, given they are unreviewed? What is missing from them (client certificate revocation without a CRL, rustls
   configuration, bridge limits, the SHA-1 in the upgrade answer)?
8. Is the in-process `security-framework` Keychain use in `proto/klatch/src/keys/macos.rs` acceptable? `SECURITY.md`
   says klatch starts no `security` tool on macOS (#2266), so there is no child process and no command line to carry a
   key; a test (`security_md_macos_keystore.rs`) keeps that statement and the code in step.
9. Which findings from this review are high and block the 1.0 gate, and which are accepted limits for the local-only
   0.x line? For each, who owns the ticket and what is the disposition (fixed, accepted, deferred with a date)?
10. Is `SECURITY.md` honest and complete about same-user limits, plaintext in use, direct messages, claims and the
    screening miss rate? What would you change before it becomes a promise (see the checklist for #438)?
11. Replay and request binding (#2289, decided 2026-12-05 and confirmed 2026-12-06, taken from the ticket): the local
    transports (stdio, the Unix socket, loopback HTTP) accept the bearer-credential model, so a recorded request replays
    while its credential is live, and the replay tests named above say so. Should a per-connection nonce or an HMAC
    over the request be added, and must it be before any remote exposure (#1061)? Is the credential lifetime (idle
    timeout, cap, revoke on reissue, #2344) a sufficient bound for a local-only 0.x release, and are the untested
    cases (WebSocket and event-stream replay, a forwarded ssh session, the unlock window inside one `klatch admin
    shell`) acceptable?
12. Seat takeover trust model (#2771; read in `proto/klatch/src/domain/seat.rs` and `proto/klatch/src/member/seat.rs`):
    the same local user may take over a held seat with `klatch seat claim NAME --takeover`, because a local-only klatch
    trusts the operating system user; a seat with a credential needs that credential; the holder is a session id string
    that nothing authenticates; the policy is fixed when the seat is created; the fence covers hooks only in the first
    slice; every claim, takeover, refusal and release is an audit row. Is "same user may take over" an acceptable
    default given that a same-user process is already outside the threat model, or should takeover of any seat that has
    room memberships need the credential? Does the epoch fence close the impersonation it is meant to, and what does a
    takeover give the taker that the typed name did not (room memberships, unread mail, open asks, live claims)?
13. Post-quantum posture (epic #2838, owner decision 2026-12-14: narrow scope; the inventory is in SECURITY.md,
    section "Cryptographic inventory and agility"): the store, the sealed values, the passphrase verifier and the digests
    are symmetric or hash primitives at 256-bit sizes, which a quantum computer does not threaten; the public-key
    exposure is limited to the Jev HTTPS client (X25519, secp256r1 or secp384r1 only in the locked `rustls` provider,
    so recorded traffic could be read later), the experimental mutual TLS listener (off unless configured, loopback
    only) and the release signing chain (cosign and GitHub attestations, chosen by Sigstore and GitHub). Is that the
    right reading, is the inventory complete, and is gating remote transports on a hybrid key exchange (#2834) the right
    control? Are the 192-bit random nonce, the 256-bit keys and the Argon2id verifier acceptable for a long-lived store?
14. Delivery tracking and questions (#2769, #2767): the retry driver acts for no principal, runs from any hook, and moves
    a recipient's wake cursor backwards; the sender learns after 15 minutes that a message was not acted on. Does that
    leak anything about the recipient that its clearance or room membership should hide, and is the unauthenticated
    driver acceptable? Is authorizing a question's promotion by comparing member names acceptable at the strength of the
    typed name?

# Security review pack for the independent reviewer (#167)

A starting kit for the person who reviews klatch's threat model, cryptographic design and implementation before the
first unmarked release (epic #152, ticket #167). It is prepared in advance on the owner's decision of 2026-12-05 and
changes no behaviour. The ticket's done-when is a written review whose findings are tickets, every high finding fixed,
and SECURITY.md published; this pack is only the map.

## Status of this pack

- **Nobody outside this project has reviewed any of this.** Every statement below was written by the project's own
  agents. The code and its tests are evidence, not a review.
- Every table row says how its claim was obtained. **read in code** means a person or agent opened the file at the
  path and read the named function, constant or type on 2026-12-05 (main at the commit this pack was merged on).
  **taken from** a document means the claim is that document's, which has not been re-checked against the code here.
- A document test (`proto/klatch/tests/security_review_pack.rs`) fails when a file path cited here stops existing, when
  a function, constant or test named in a table row stops being defined in the file of that row, when a row lacks its
  basis, and when a source file that calls a crypto library is missing from the call-site tables. It does not check
  that a sentence is still true. Treat every sentence as a lead to verify, not a finding.
- Scope of the release this is for: a public local-only 0.x pre-release (decision #419). The 1.0 gate is #152 with
  #167 and #438 (owner decision 2026-12-05). Remote exposure (#1061) is refused until the review is done (owner
  decision 2026-12-03).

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

Sources of truth, in this order: the code, the tests, `SECURITY.md`, `DESIGN.md` section 23 and section 32 items 1, 4,
12 and 13, `PROTOCOL.md`, `README.md`. The project's own guard tests are described in `CONTRIBUTING.md`.

## Threat model summary

All of this section is taken from SECURITY.md and DESIGN.md section 23; the code reading is in the later sections.

### The binding maxim (taken from DESIGN.md section 23)

All data is encrypted at rest and on the wire, and zero trust is inherent: a request is trusted because it is
authenticated and authorized, never because of where it comes from; identity, clearance and claims are checked on every
request; credentials are short-lived; clearance is also enforced by keys (a sealed label's key is held only by members
cleared for it); a breach has a small blast radius. Requirements R32 to R40 of that section list the obligations.
R40 makes external review a gate for an unmarked release.

### What is protected (taken from SECURITY.md "What is protected")

- At rest: the store is a SQLCipher database (AES-256, authenticated per page) under a random 256-bit key. A copied
  file, backup or synced folder shows no message, room, sender or time, and a changed page is detected. Archives and
  backups are encrypted the same way. Store files are mode 0600 and directories 0700 on Unix.
- Sealed labels: a label can be sealed so message bodies and payloads are field-encrypted under a per-label key, bound
  to the message id, label and field, so a moved or altered body does not open.
- Keys: a key file readable only by the user on macOS, the Secret Service or a 0600 file on Linux; never in the
  environment, a command line, a log or a crash report; wiped from memory when dropped; a recovery code restores it.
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
- Identity: a member name is as strong as the process that typed it unless the member holds a worker key bundle. A key
  bundle proves a member, not its harness.
- Plaintext while in use: messages are plaintext in memory and in the reading agent's context.
- A direct message is private from other members, not from the human who runs klatch.
- The default channel-safety screening is a coarse filter with a measured miss rate, not a boundary.
- Claim text, release notes and statuses are not sealed (#378, owner decision 2026-11-21).
- Copies made before a label key rotated still open with the old label key.
- Claims are advisory to every route into a file except the claim hook.
- Loopback HTTP is plaintext TCP on one machine, defended only by the credential.
- The macOS binaries are not signed or notarized (#424).

### The same-user limits, as decided (taken from the tickets named)

- #371, #318, #1261, #1581: spikes #2198 (macOS) and #2199 (Linux, `design/items/2199-linux-key-custody-no-daemon.md`)
  found no mechanism short of a signed helper (tied to #424) or a separate-uid helper that holds against a same-user
  process. The key-custody options are in `design/items/318-key-custody-options.md`. Owner decisions 2026-12-04:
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
  without a daemon: only a separate-user helper held (`design/items/2199-linux-key-custody-no-daemon.md`). A hostile
  process under the same account is out of scope for the first release; a signed helper or external review revisits it.
- The #371, #1261 and #1581 tickets were still open at the time of writing (each closes when the SECURITY.md text above
  lands); #318 was closed on 2026-12-05 as an accepted limit.

## Cryptographic and key-handling call sites

Every file that calls a crypto library appears below (the document test enforces it). Paths are from the repository
root. Libraries (taken from the crate manifests `proto/klatch/Cargo.toml` and `proto/klatch-server/Cargo.toml`, read in
code): `rusqlite` with bundled SQLCipher, `chacha20poly1305`, `argon2`, `sha2`, `hmac`, `subtle`, `zeroize`,
`getrandom`, `rustls` with the ring provider, `ring`, `tungstenite` (frame layer only), `rcgen` (a dev-dependency in both manifests). The
crate-level rule against weak or home-grown crypto is in `proto/deny.toml` (bans on md5, sha1 crates, des, rc4,
rust-crypto, openssl and others; read in code).

### A. The SQLCipher store: keying, rekeying, conversion, backup, archives

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/store/sqlite/connect.rs` | `unlock`, `rekey`, `cipher_version` | `unlock` sets `PRAGMA key` to the raw hex key first on every connection, refuses a build with no SQLCipher (empty `cipher_version`), and maps a "not a database" error to the wrong-key message without putting the key in it; `rekey` runs `PRAGMA rekey` | read in code |
| `proto/klatch/src/keys/key.rs` | `generate`, `expose`, `sqlcipher_pragma` | the 32-byte key from getrandom, held in Zeroizing; the pragma value is `x'<64 hex>'` in a `Zeroizing<String>`; equality uses constant-time comparison | read in code |
| `proto/klatch/src/store/sqlcipher_init.rs` | `sqlcipher_ready`, `key_probe` | one-time SQLCipher start-up before any thread opens a database, with a probe of `PRAGMA key` (#1933); a guard test checks every open calls it | read in code |
| `proto/klatch/src/store/encrypt.rs` | `ensure_encrypted`, `convert`, `copy_once`, `verify_copy`, `check_opens`, `swap`, `scrub_and_remove`, `restore_backup` | converts a plaintext database to SQLCipher with sqlcipher_export, checks the copy opens with the key, passes cipher_integrity_check and has the same table count and schema version, swaps it in, then overwrites and removes the plaintext; `restore_backup` verifies a backup opens under the key first | read in code |
| `proto/klatch/src/store/sqlite/backup.rs` | `backup_to` | writes an encrypted backup with sqlcipher_export to a partial file under the given key, then places it | read in code |
| `proto/klatch/src/store/sqlite/archive.rs` | `rekey_archives`, `rekey_archives_in`, `copy_rekeyed`, `archive_before`, `restore_archive`, `list_archives` | archives are SQLCipher files; rekeying exports each to the new key and replaces it; listing reports a tampered archive as damaged and a plaintext one as unencrypted | read in code |
| `proto/klatch/src/store/sqlite/archive_keys.rs` | `open_archive`, `reseal_archives`, `wrap_archives` | opens an archive under the store key and re-protects label-sealed text in archives when a label key rotates or is first sealed | read in code |
| `proto/klatch/src/store/sqlite/integrity.rs` | `check_store`, `open_read_only`, `page_check` | read-only keyed open and a page integrity check for `klatch doctor` | read in code |

### B. Key sources and custody

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/keys/source.rs` | `KeySource`, `FileFirst`, `create`, `open_or_create`, `default_source`, `store_key_name` | the key-store interface (get, put, delete); on macOS `FileFirst` keeps new keys in a 0600 file and migrates a legacy Keychain item on first read (#480); `store_key_name` names the key by a SHA-256 of the canonical store path | read in code |
| `proto/klatch/src/keys/file.rs` | `FileKeys` | key file: `get` refuses a file with any group or other permission bit, and a file not exactly 32 bytes; `put` writes a temp file with mode 0600 from the first byte, syncs, and renames over | read in code |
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
| `proto/klatch/src/proof/mod.rs` | `prove`, `init`, `change`, `reset`, `prove_by_recovery_code`, `recovery_proof_for_restore`, `recovery_proof_for_recover`, `set_window` | charges a wrong attempt before checking it, per terminal; `reset` and `prove_by_recovery_code` compare in constant time; the recovery code stands in for the passphrase only for recover, restore and `reset` | read in code |
| `proto/klatch/src/proof/tty.rs` | `output_is_the_prompt_terminal`, `input_and_output_are_one_terminal`, `is_controlling_tty`, `terminal_label` | decides whether the passphrase prompt and the output are one real terminal (device and inode compare) and restores the terminal on a signal; the secret is read in Zeroizing | read in code |
| `proto/klatch/src/admin/mod.rs` | `confirm_label` | the typed-back confirmation text; for a name that had to be cleaned it adds the length and the first 8 hex digits of its SHA-256 so lookalikes differ | read in code |
| `proto/klatch/src/admin/keys.rs` | `recovery`, `recover`, `rotate_key`, `rotate_label_key` | the `klatch admin` handlers for the key acts, each behind the proof | read in code |

### E. Credentials, bundles and identity

| File | Function or item | What it does | Basis |
|---|---|---|---|
| `proto/klatch/src/keys/bundle.rs` | `Token`, `generate`, `hash`, `matches`, `parse`, `Bundle`, `write`, `read` | a credential is 32 random bytes printed as `KLATCH-CRED-` plus Base32; the store keeps only `SHA-256("klatch credential v1" followed by the token)`; `matches` compares hashes in constant time; a bundle file is written with mode 0600 and read only if no group or other bit is set | read in code |
| `proto/klatch/src/gateway/gateway/workers.rs` | `check_credential`, `verify_credential`, `end_credential`, `admin_revoke_credential` | a token verifies only if the member's stored hash matches, it is not revoked and the current time is before expiry; the refusal text is the same for an unknown member and a wrong token | read in code |
| `proto/klatch/src/gateway/gateway/roles.rs` | `check_credential_live` | every request from a verified principal re-checks that its credential has not ended and renews the idle window | read in code |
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
| `proto/klatch/src/member/custody.rs` | `rotating_the_key_moves_the_archives_to_the_new_key_so_they_still_restore`, `rotating_with_an_archive_that_does_not_open_refuses_and_changes_nothing` | read in code |
| `proto/klatch/src/member/custody/label_rotation_tests.rs` | `rotating_a_label_key_moves_every_message_and_the_archive_and_the_old_key_opens_none`, `rotating_one_label_leaves_another_sealed_label_alone` | read in code |
| `proto/klatch/src/member/custody/label_recovery_tests.rs` | `a_code_that_opens_nothing_of_the_label_is_refused_and_the_right_one_is_stored`, `a_sealed_label_with_nothing_sealed_takes_no_code_and_says_how_to_make_a_key` | read in code |
| `proto/klatch/src/store/sqlite/tests/archive_rekey.rs` | `rekeying_moves_every_archive_to_the_new_key_and_keeps_its_messages`, `a_rekey_that_died_half_way_leaves_every_file_under_one_of_the_two_keys_and_can_be_repeated` | read in code |
| `proto/klatch/src/keys/source.rs` | `rotating_replaces_the_key_and_revoking_removes_it` | read in code |
| `proto/klatch/src/gateway/gateway/tests/worker_credentials.rs` | `a_verified_principal_is_refused_on_the_next_request_once_its_credential_expires`, `a_verified_principal_is_refused_on_the_next_request_once_its_credential_is_revoked` | read in code |
| `proto/klatch/src/store/sqlite/tests/credentials.rs` | `a_revoked_expired_unknown_or_legacy_credential_is_never_renewed`, `a_member_with_a_live_credential_cannot_be_issued_another_until_it_is_revoked_or_expires` | read in code |
| `proto/klatch-server/tests/mcp_http.rs` | `a_revoked_credential_is_refused_on_the_next_request` | read in code |
| `proto/klatch-server/tests/ws_caps.rs` | `a_request_on_a_socket_whose_credential_was_revoked_is_refused_and_the_socket_is_closed_1008` | read in code |
| `proto/klatch-server/tests/tls_crl.rs` | `a_revoked_client_certificate_is_refused_at_the_handshake_and_an_unlisted_one_connects` | read in code |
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
| `proto/klatch-server/tests/tls_listener.rs` | `there_is_no_option_to_skip_verification_or_serve_clients_without_a_certificate`, `plaintext_http_off_loopback_is_still_refused`, `a_client_without_a_certificate_is_refused_at_the_handshake` | read in code |
| `proto/klatch-server/tests/tls_wire.rs` | `behind_a_valid_certificate_every_route_still_needs_a_live_credential_for_the_member_named` | read in code |
| `proto/klatch-server/tests/ws_wire.rs` | `over_tls_no_certificate_another_ca_an_expired_one_and_plaintext_never_reach_the_upgrade` | read in code |

### Replay

Be precise about what exists. A credential is a bearer token: it can be replayed by anyone who holds it until it
expires or is revoked, by design, and there is no per-message nonce or signature on the local transports (ticket #2289
records the decision). #2267 added tests that resend a recorded request or exchange, per transport and proof. Replay
tests that exist:

| File | Tests | Basis |
|---|---|---|
| `proto/klatch-server/tests/mcp_http.rs` | `a_recorded_post_resent_after_its_credential_is_revoked_is_refused_and_posts_nothing`, `a_recorded_post_resent_after_its_credential_expired_is_refused_and_posts_nothing`, `a_recorded_request_resent_while_its_credential_is_live_is_answered_again_and_only_the_flood_rule_stops_a_post` | read in code |
| `proto/klatch-server/tests/client_socket.rs` | `a_recorded_exchange_replayed_after_its_credential_is_revoked_is_refused_and_posts_nothing`, `a_recorded_exchange_replayed_after_its_credential_expired_is_refused_and_posts_nothing`, `a_recorded_exchange_replayed_while_its_credential_is_live_is_accepted_again` | read in code |
| `proto/klatch/tests/replay_stdio.rs` | `a_recording_fed_to_a_process_with_a_revoked_bundle_is_refused_and_posts_nothing`, `a_recording_fed_to_a_process_with_an_expired_bundle_is_refused_and_posts_nothing`, `a_recording_fed_to_a_process_of_another_identity_acts_as_that_identity_never_as_the_worker`, `a_recording_fed_to_a_process_with_a_live_bundle_is_taken_again_a_fact_and_not_a_defence` | read in code |
| `proto/klatch-server/tests/tls_replay.rs` | `a_recorded_mutual_tls_session_sent_again_to_the_listener_does_nothing`, `a_client_that_would_resume_or_send_early_data_still_gets_a_full_handshake` | read in code |
| `proto/klatch/src/proof/tests.rs` | `another_process_does_not_share_the_unlock`, `an_unlock_earned_before_a_change_of_passphrase_is_void` | read in code |
| `proto/klatch/tests/admin_proof.rs` | `the_passphrase_in_the_environment_an_argument_or_a_pipe_is_never_read`, `three_wrong_passphrases_lock_even_the_right_one_out_for_a_while` | read in code |
| `proto/klatch/tests/admin_proof_passphrase.rs` | `the_shell_asks_once_and_a_second_process_still_asks`, `changing_the_passphrase_needs_the_old_one_and_then_only_the_new_one_works` | read in code |
| `proto/klatch-server/src/webhook_intake_tests.rs` | `a_replayed_signed_body_with_a_fresh_delivery_id_is_dropped`, `the_same_body_under_another_event_name_is_not_a_replay`, `an_unsigned_repeat_does_not_poison_the_delivery_cache` | read in code |
| `proto/klatch/tests/model_replay.rs` | `model_traces_replay_against_the_real_gateway` | read in code |

Not refused, and said so in SECURITY.md: a recorded request while its credential is live is accepted again (an identical
post inside 60 seconds is stopped only by the flood rule, which is not replay protection). Not covered by any test:
replay on WebSocket and event streams, on a forwarded ssh session, inside a live TLS connection by a holder of its keys,
and of the unlock window within one `klatch admin shell`.

The last row replays model traces of the claim protocol against the real gateway; it is a model-conformance test,
not an attacker replay test, and is listed so the reviewer does not mistake the word.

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

The owner decisions below are taken from the tickets and `SECURITY.md`; they were read on 2026-12-05.

| Ticket | Limit | Owner decision recorded |
|---|---|---|
| #371 | The macOS key is readable by any program of the same user (a 0600 file now; the Keychain item is legacy and allow-all). Binding the item to a signed binary waits for signed releases (#424) | 2026-11-21: a hostile same-account agent is not in the threat model for now. 2026-12-04: Q1 a hostile same-account process is not in the threat model for the first public release; Q2 signing is decided with #424. Open |
| #1261 | A same-user process that opens the store with the key can rewrite the admin verifier and failure counter | 2026-12-04: documented known limit; Linux spike #2199 found no daemonless mechanism that holds; macOS spike #2198 needs a signed helper. Open |
| #1581 | A change made by SQL on the open store to the admin rows is not audited | 2026-11-25: wait for a key place and build a MAC then, no trigger now; blocked on the same spikes. Open |
| #2198 | Spike: an unsigned or Apple-Development-signed CLI binary cannot create a user-presence Keychain item (-34018); a legacy trusted-app prompt did appear per read, which is a gate on the human and not on an agent that can drive the UI | result 2026-12-04, correction 2026-12-05; needs a threat-model judgment. Open |
| #2219 | KeePassXC as the Secret Service provider raises an Access Request on every key read; a headless hook cannot answer it, so klatch waits about 10 seconds and then falls back to the key file; a locked database fails closed (fix in PR #2236) | 2026-12-05: documented as a known limit (SECURITY.md Keys, PR #2241), no code change; measured in a container, a real desktop is not verified. Open |
| #378 | Claim reasons, release notes and statuses are plain text inside the encrypted store | 2026-11-21: documented, not sealed. Closed |
| #318 | Admin proof by Keychain or OS user instead of the typed passphrase | 2026-12-05: closed as an accepted limit for the first release; reopen with #1061 or a signed-helper design |

Other limits stated in `SECURITY.md` "What is not protected" and "Known limits of the source guards": the guard tests
read source text and cannot see macro output, `cfg_attr` paths or symbols resolved at run time; the admin passphrase
does not stop a relayed terminal; the default channel-safety screening is a coarse filter with a measured miss rate.
The key-custody design record is `design/items/318-key-custody-options.md`.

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
cargo test -p klatch --test protocol_fuzz
cargo test -p klatch --test no_plaintext
cargo test -p klatch --lib encryption                    # the store tests named above run in the library
cargo test -p klatch-server --test tls_listener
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
- Several crypto crates are optional dependencies behind features in `proto/klatch/Cargo.toml` (the default feature is `cli`); the reviewer should check which are on in the shipped archives.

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

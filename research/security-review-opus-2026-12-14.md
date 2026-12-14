# Security review of klatch, 2026-12-14 (AI model review)

This review was done by an AI model (Claude Opus), run as an agent with read access to the repository. It is not a
human third-party audit and does not satisfy the "independent review" gate of #167 on its own. It reviewed the tree at
the worktree head (main at `2c64cede`, store schema 53).

## Summary and verdict

I found no high-severity bug in the cryptographic primitives or their direct use. SQLCipher keying, the sealed-value
format, credential hashing and comparison, the Argon2id verifier, and the key and bundle file handling are implemented
the way the pack says, with minor exceptions. The main problems are in the trust model and in what the documents claim.

- **Workers hold the store key.** Every worker key bundle carries the full SQLCipher store key (R1). Worker credentials,
  clearance, roles, revocation and the seal flag are therefore enforced only for workers that choose to go through the
  gateway. A worker that opens the store directly can undo any of them. The `team` sandbox does not change this.
- **A typed name gets the named member's standing.** An unverified typed member name gets that member's role,
  clearance and sealed-label keys, even when the member holds a credential (R2). Two sentences in SECURITY.md are
  false as a result: the one about sealed labels against a same-user process, and "unless the member holds a worker
  key bundle".
- **The channel push sends message text.** It forwards short bodies with hidden Unicode left unescaped, contrary to its
  own header and to the pack (R3).
- **Other findings** are low or informational: a consent race on the plaintext adoption check, no rollback detection,
  unvalidated seat session ids, name-only authorization in the question fold, request-flood costs, and unwiped secret
  copies.

For a local-only 0.x release whose stated threat model excludes a hostile same-user process, I would not call any
finding release-blocking on its own. R1 and R2 should be either fixed or stated plainly in SECURITY.md before release,
because the documents currently promise more than the code gives.

Confidence: high for the findings with code citations, which I read myself (R1 to R8, R11). Medium for R9, R10 and
R12, which came from sub-readers; I re-read the key lines for R10 and R12 only.

What I did not cover: the TLS, CRL and WebSocket code beyond a skim; the macOS Keychain and Linux `secret-tool` code
beyond what is cited; the admin terminal-proof code (`proof/tty.rs`) beyond its `unsafe` count; the screening corpora;
and dynamic testing. I ran nothing: no cargo build, no test, no fuzzing.

## Method

**Read myself:**
- `research/security-review-pack.md` and `SECURITY.md`: what is and is not protected, and the cryptographic inventory.
- Store keying and sealing: `proto/klatch/src/store/sqlite/connect.rs`, `store/encrypt.rs` (conversion, consent,
  scrub), `store/sqlite/seal.rs`.
- Keys and credentials: `keys/sealed.rs`, `keys/key.rs`, `keys/recovery.rs`, `keys/bundle.rs`, `keys/source.rs`
  (`store_key_name`, `default_source`), `proof/verifier.rs`.
- Custody: `member/custody.rs` (`key_home`, `open_store_in`, the consent gate, `label_ring`).
- Identity and authorization: `member/identity.rs` (`identify`, `identify_by_credential`), `gateway/identity.rs`
  (`LocalIdentity`), `gateway/gateway/workers.rs`, `gateway/gateway/roles.rs` (`check_guard`, `check_role`,
  `credential_ended`), `gateway/gateway/policy.rs` (`clearance_of`, `sealed_labels_within`), `member/mod.rs` (label
  key loading).
- Seats: `domain/seat.rs`, `store/sqlite/seats.rs`, `member/seat.rs`.
- Delivery: `domain/delivery.rs`, `gateway/gateway/delivery_retry.rs`, `store/sqlite/delivery.rs`.
- Questions: `domain/questions.rs`, `commands/questions.rs`.
- Text shown to models: `domain/hook.rs` and `domain/text.rs` (how bodies reach a model), and
  `proto/klatch-server/src/channel.rs`.
- Sandbox and build: `proto/scripts/team` (`write_sandbox_profile`), the crate manifests and the `Cargo.lock` versions.
- Temp files: `libsqlite3-sys` 0.40.0 `build.rs` (the compile-time temp store).

**Delegated:** two read-only sub-readers, also AI, covered parts of the code. One covered local transports, DoS and
`unsafe` (`klatch-server` loopback, HTTP, daemon and socket code, `client/`, `session/`). The other covered SQL built
from strings, file modes, temp files, panics and secrets in logs or argv. Their results are used only where marked
"(sub-reader)". I re-read the cited lines for R10 and R12.

**Ran:** only `grep`, `sed` and `date`. No build, no test, no product run. Nothing under `~/.klatch` or any keystore
was touched.

## Findings

### R1. Medium. Every worker key bundle carries the full store key, so worker credentials, clearance, revocation and sealing are advisory against the worker

**Where:**
- `proto/klatch/src/keys/bundle.rs`, `Bundle::text`: the line `store <64 hex>` is written for every bundle, via
  `push_hex(&mut text, self.store_key.expose())`.
- `bundle.rs`, `Bundle::read`: `store` is required ("the bundle has no store key").
- `bundle.rs`, `into_source`: hands that key to the worker process.
- `proto/klatch/src/member/custody.rs:44-58`, `key_home`: with `KLATCH_IDENTITY_FILE` set, the bundle is the key source
  and the worker opens the SQLCipher store itself.

**What is wrong:** a worker process holds the same key as the human. It can open `rooms.db` with rusqlite or the
`sqlcipher` shell, bypass the gateway, and then do any of the following:
- read every room that is not sealed, including DMs it is not in and rooms above its clearance;
- un-revoke or extend its own credential (`UPDATE credentials ...`);
- give itself a role or a clearance (`policy` rows `role:<name>`, `clearance:<name>`);
- delete the `sealed:<label>` policy row, after which `seal_text` (`store/sqlite/seal.rs:27`) stores new posts in that
  label as plain text;
- rewrite the admin verifier or the failure counter;
- write audit rows.

Rotating the store key revokes this, but revoking the credential does not.

The `team` sandbox (`proto/scripts/team`, `write_sandbox_profile`, lines 229-251) denies other workers' bundles,
`~/.ssh`, `~/.config/gh`, `~/.aws`, `~/.gnupg` and `Library/Keychains`. It allows:
- reading the worker's own bundle;
- writing to `$KLATCH_HOME` (and `$KLATCH_KEY_DIR` when it is set);
- reading `~/.local/state/klatch/keys`, the default key directory on macOS (`custody.rs:24-38` and
  `keys/source.rs:223-233`), where every label key also lives.

So a sandboxed worker can also read every sealed label's key.

SECURITY.md says workers are not sandboxed against a readable and writable store, and that a same-user process is out
of scope. But it presents credentials as "short-lived ... revocable, and checked live on every request" and the binding
maxim promises "a breach has a small blast radius". It never says that the bundle is the store key.

**Failure scenario:** a prompt-injected worker under the default team sandbox opens the store with the key from its own
bundle. It reads the DMs between the human and other workers and sets `clearance:<itself>` to the top label. It then
deletes `sealed:secret` and reads future `secret` posts in plain text. When the human revokes its credential, it sets
`revoked=0` again.

**Fix:**
- Short term:
  - say this plainly in SECURITY.md ("a worker bundle contains the store key; a worker can do anything the human's
    klatch can do to the store");
  - add `~/.local/state/klatch/keys` and `$KLATCH_KEY_DIR` to the sandbox's read-deny list;
  - stop listing credential revocation as a control against workers.
- Real fix: workers carry only the credential and talk to a daemon (the Unix socket already exists) that holds the
  store key and the label keys. The owner declined "a daemon owning the keys" for the same-user threat. This finding
  is about bounding the agents klatch itself launches, which is a different question from the same-user threat.

### R2. Medium. A typed (unverified) name gets the member's role, clearance and sealed-label keys, even for a credentialed member; two SECURITY.md sentences are false

**Where:**
- `gateway/identity.rs:139-163` (`LocalIdentity::resolve`): a declared name becomes `Principal::unattributed(name)`.
- `member/identity.rs:428-511` (`identify`): there is no refusal of a typed name that equals a credentialed member's
  name.
- `gateway/gateway/roles.rs:256-271` (`check_role`): uses `role_of(&who.member)`, which reads the policy by name only.
- `gateway/gateway/roles.rs:179-198` (`credential_ended`): returns `None` for an unattributed principal, so the live
  credential check passes it.
- `gateway/gateway/policy.rs:52-57` (`clearance_of`) and `:61` (`check_clearance`): clearance is by name.
- `gateway/gateway/policy.rs:244-252` (`sealed_labels_within`) and `member/mod.rs:245-249`: the CLI loads the label keys
  that the typed name's clearance reaches.

**What is wrong:**
- `KLATCH_NAME=<admin agent or a cleared worker> klatch ...` from any process of the user acts with that member's role
  and clearance, and gets the plaintext of sealed labels that member is cleared for. Messages show "(unverified)", and
  some folds ignore unverified words (`merged:`, #2034). Authorization, clearance and label-key release do not.
- SECURITY.md "Identity" says a name is spoofable "unless the member holds a worker key bundle". Holding a bundle does
  not stop anyone else from typing the name.
- SECURITY.md "A direct message is private from other members, not from the human" says "a hostile process of yours can
  read a dm like any message, except text in a sealed label, which stays encrypted everywhere but the reading agent's
  context". That is false in two ways: the label keys sit in the same key source as the store key, and a typed cleared
  name gets them from klatch itself.
- The pack's maxim "clearance is also enforced by keys (a sealed label's key is held only by members cleared for it)"
  holds only for the bundle's own label list. It does not hold for the local keystore.

**Failure scenario:** an agent session reads an injected message and runs `KLATCH_NAME=archivist klatch read secret-room`,
where `archivist` is a cleared worker with a credential. It gets the sealed text. The gateway records nothing unusual
beyond the unverified mark on any post it makes.

**Fix:** at minimum, correct both sentences. In code, refuse an unattributed principal whose name has a credentials row,
on the members' gateway (`check_guard`). Then require `Attribution::Verified` for any role other than none and for
clearance above the floor. Release label keys only to a verified principal. The tests already encode the intended
shape for `merged:` words; extend the same rule to roles, clearance and keys.

### R3. Low-medium. The channel push carries message text, with bidi, zero-width and tag characters unescaped

**Where:**
- `proto/klatch-server/src/channel.rs:200-213` (`Selector::look`): when exactly one message is unread and its body has
  at most 160 characters (`SHOW_WHOLE_CHARS`, line 153), `text_of` puts it in the event.
- `channel.rs:80-83` (`Live::text_of`): returns the raw `m.body`.
- `channel.rs:117-131` (`Event::content`): quotes the body in the push.
- `channel.rs:156-160` (`one_line`): replaces control characters only.

**What is wrong:**
- The module header (lines 7-9), the `content` doc comment (lines 117-118) and the pack (section H4: "never message
  text") all say the push carries no message text.
- The hook digest escapes `hidden_format` characters through `body_flat` (`domain/hook.rs:171-174`, `domain/text.rs:237-275`).
  The channel push does not. Bidi overrides, zero-width characters and Unicode tag characters (U+E0000 block) reach the
  model as is.
- Posts do not refuse these characters: `hidden_format` is enforced only on claim paths.

**Failure scenario:** a member posts a 150-character message whose visible text is benign and whose tag characters
spell an instruction. The channel push delivers it straight into the idle session's context with no escaping. The hook
path would have shown it as `\u{e00xx}` escapes.

**Fix:** pass the body through `klatch::domain::body_flat` (or `body_pieces` with `whole_pieces`) instead of `one_line`,
and correct the three statements. Alternatively, drop the text from the push as originally designed.

### R4. Low. The consent for adopting a plaintext store is checked outside the lock that the conversion runs under

**Where:**
- `member/custody.rs:229` (`refuse_unconsented_plaintext`, no lock).
- `member/custody.rs:236-241`: the backup happens only if the file is plaintext at that moment, then `ensure_encrypted`
  runs.
- `store/encrypt.rs:210-239` (`ensure_encrypted`): re-reads `is_plaintext` under `lock_dir` and converts, with no
  consent parameter.

**What is wrong:** #2245 says a plaintext file at the store path is never adopted without `KLATCH_MIGRATE_PLAINTEXT=1`.
If the file becomes plaintext between line 229 and the check inside `ensure_encrypted`, it is converted under the real
key with no consent. If the swap lands after line 236, there is also no backup and no stderr notice.

**Failure scenario:** a store directory that a sync client or a second account with write access can change. The writer
renames a forged plaintext database over `rooms.db` during an ordinary command. Its rows (policy, grants, audit) are
encrypted and trusted. The window is short, and the attacker needs write access to the store directory, which is 0700
by default. Hence low.

**Fix:** pass the consent into `ensure_encrypted` and refuse there, under the directory lock, when the file is plaintext
and consent is absent.

### R5. Low. No rollback detection; a missing store is silently re-created empty under the existing key

**Where:** `member/custody.rs:228-283` (`open_store_in`, `open_beside_rotation`) and `store/sqlite/connect.rs:259-292`
(`try_open`).

**What is wrong:** nothing outside the store records a generation or high-water mark. An older copy of `rooms.db` under
the same key (from sync history, Time Machine, or a backup put back by hand) opens without complaint. Revocations
(`credentials.revoked`), removed grants, the passphrase verifier and audit rows all roll back with it. If the file is
deleted while the key exists, a fresh empty store is made with no warning (`has_data` is false, `try_open` creates it).

**Failure scenario:** a worker credential revoked yesterday is live again after a synced folder restores last week's
`rooms.db`.

**Fix:** keep a monotonic counter beside the key in the key source, mirrored in the store. Refuse (with a doctor hint) a
store whose counter is lower. Refuse to create a new store when a key exists for that path, unless asked explicitly.

### R6. Low. The seat holder id is unvalidated: an empty id passes a credentialed seat's check, and ids are written raw into audit rows

**Where:**
- `domain/seat.rs:85-91` (`settle`): checks `seat.holder == claim.session` before the credential policy.
- `store/sqlite/seats.rs:114-130` (`do_release_seat`): `WHERE holder_session=?2`.
- `member/identity.rs:487-497`: passes any `session_id` string from the hook's standard input.
- `member/seat.rs:139-155` (`run_claim`): passes `--session` unchanged.
- `store/sqlite/seats.rs:60, 75, 87` (audit details `holder={session} ...`).

**What is wrong:** the session id is any string, including an empty one or one with spaces.
- **Empty id:** on a released seat (`holder_session=''`), a hook with `"session_id": ""` gets `Held`, and so proceeds,
  even when the seat's policy is `credential`. A SessionEnd with `""` "releases" an unheld seat and writes a
  `seat-release` row.
- **Spaces:** a session id such as `x previous=y epoch=1 via=claim` forges fields inside the audit detail text.

Impact is small because seats are not an authorization boundary (R7).

**Fix:** validate session ids (non-empty, bounded length, a fixed printable alphabet) at both entry points. Put the
credential check before the "already held" short cut.

### R7. Informational. A seat is a coordination aid, not a fence; a takeover grants nothing that typing the name did not

**Where:**
- `member/identity.rs:487`: the seat is consulted only when `is_hook` is true.
- `store/sqlite/api/members.rs:65`: `seat_superseded_by` has no caller outside the store API and tests.
- `domain/seat.rs:85-108`.

**What is wrong:** none of the following passes through a seat check:
- a non-hook CLI call under a typed name (`post`, `read`, `claim`, `admin` flows aside);
- any socket or HTTP call;
- a process that types the name without being a hook.

A displaced session keeps acting under the name through the command line. A "takeover" changes only which session's
hooks are refused. Everything the seat holder could reach (room memberships, unread mail, open asks, live claims) is
keyed by the member name, which any same-user process already gets by typing it (R2).

**Fix:** see the answer to question 12.

### R8. Low. Question and ask folds authorize by sender name only, ignoring attribution

**Where:**
- `domain/questions.rs:120-134` (`open_questions`): compares `m.sender != q.sender` and `m.sender == q.sender`, and the
  promoter against the asker or addressee.
- `domain/questions.rs:111-113` (`may_promote`).
- `commands/questions.rs:118` and `:149`.

**What is wrong:** a verified question from credentialed `alice` can be closed or promoted by an unverified typed `alice`.
The project already ignores unverified words under credentialed names for `merged:` (#2034); questions and promotions
do not. This is consistent with SECURITY.md's name strength, but inconsistent with the rule the project applies
elsewhere.

**Fix:** carry attribution into the fold. When the question's sender is verified, accept a close or promotion only from
a verified message of the same name.

### R9. Low (documented). Failed credentials cost a store write each; a flood degrades the refusal record and every writer (sub-reader)

**Where** (sub-reader citations): `session/backend.rs:156-163` → `workers.rs:200-203` (`verify_credential`) →
`policy.rs:110-118` (`note_refusal`) → `store/sqlite/api/policy.rs:179-213`.

**What is wrong:** any local user who can reach the loopback port causes an IMMEDIATE write transaction per bad request.
The throttle (#2255) bounds the table, not the write-lock traffic. SECURITY.md documents the bound.

**Fix:** keep failed-credential refusals for unknown members in memory only, or rate-limit them per member name before
the store.

### R10. Low (partly documented in code). Unauthenticated connections can occupy HTTP slots; the webhook intake has no pre-auth pool

**Where:**
- `proto/klatch-server/src/wire_http.rs:200-215` (`reply_bytes`): after a 401 it drains up to 4 MiB for up to 1 second
  while holding a session slot.
- `wire_http_preauth.rs:21-23`: the module itself says the webhook intake is not covered.

**Failure scenario:** a local process opens connections with junk credentials faster than they drain, and members get
`503 busy`.

**Fix:** shorten the post-401 drain (about 100 ms or 64 KiB) for unauthenticated requests, and give the webhook intake the
same pre-auth pool.

### R11. Low or informational. "Wiped from memory when dropped" is imprecise; several plain copies of key material remain

**Where:**
- `store/sqlite/connect.rs:298` and every other `pragma_update(None, "key", ...)` (`encrypt.rs:644`,
  `integrity.rs:106`, `archive.rs:96`). rusqlite builds the SQL text `PRAGMA key = 'x''..'''` in a plain `String`
  (sub-reader: rusqlite 0.42 `pragma.rs`).
- `keys/recovery.rs:29-32` (`check`): `[b"klatch recovery v1", key].concat()` is a plain `Vec` holding the store key.
- `keys/recovery.rs:65-74` (`recovery_code`): returns a plain `String`, and the code is the key.
- `keys/bundle.rs:39-42` (`Token::hash`): a plain `Vec` holding the token.
- The `secret-tool` stdout buffer grows before it is wrapped (`keys/linux.rs`, sub-reader).

SQLCipher's own memory wiping (`cipher_memory_security`) is off by default in 4.x and is not set.

**Impact:** only a reader of process memory or swap, which is a same-user threat and out of scope.

**Fix:** reword SECURITY.md to "best effort". Use `Sha256::new().chain_update(..)` instead of `concat`, return
`Zeroizing<String>` from `recovery_code`, and key with `execute_batch` on a `Zeroizing` SQL string.

### R12. Informational. Some encrypted partial files are created with the umask mode (sub-reader; I re-read the archive call)

**Where:** `store/sqlite/archive.rs:330-334` (`copy_due_rows`, `ATTACH ... AS ar KEY` on a new `partial`),
`archive.rs:200` (rekey copy) and `store/encrypt.rs:431` (`.encrypting`). SQLite creates each file, so its mode follows
the umask. `backup.rs` instead creates the partial 0600 first.

These files are encrypted and sit in a 0700 directory, but the claim "store files are 0600" is not true of them while
they exist.

The same calls pass the path as `to_string_lossy()`. A non-UTF-8 store path would attach a different name. This is
correctness, not security.

**Fix:** create each partial with `create_new` and mode 0600 before `ATTACH`, as `backup_to` does.

## Claims verified

| Claim (pack or SECURITY.md) | Result | Evidence |
|---|---|---|
| `unlock` sets `PRAGMA key` first, refuses a build with no SQLCipher, maps "not a database" to a message without the key | True | `store/sqlite/connect.rs:297-320`; `try_open` calls it before any other pragma (`:272-277`) |
| Every keyed open applies the key before reading | True for the paths read | `integrity.rs:105-107`, `archive.rs:95-96`, `encrypt.rs:641-645`; `encrypt.rs:413` opens the plaintext source on purpose, `:712` takes a lock on a damaged file without reading |
| `ATTACH ... KEY` and `sqlcipher_export` take bound parameters, no SQL built from paths or keys | True | `encrypt.rs:431`, `backup.rs:40`, `archive.rs:200, 331, 391` (sub-reader also found no injectable `format!` SQL) |
| Sorting and indexing never spill to temporary files | True | `connect.rs:286` sets `temp_store=MEMORY`; `libsqlite3-sys` 0.40.0 `build.rs:192` compiles SQLCipher with `-DSQLITE_TEMP_STORE=2`, so other connections default to memory too |
| Key: 32 bytes from getrandom, in Zeroizing, constant-time equality, redacted Debug | True | `keys/key.rs:7-15, 159-171` |
| The key is wiped from memory when dropped | Imprecise | R11 |
| Sealed format: XChaCha20-Poly1305, fresh random 24-byte nonce, context as AAD and not stored, unknown version or algorithm refused before decryption, failures indistinguishable | True | `keys/sealed.rs:51-130` |
| Context string `klatch message <id> under <label> field <field>`; a plain body that looks sealed is refused | True | `store/sqlite/seal.rs:16-33` |
| Credential: 32 random bytes, store keeps `SHA-256("klatch credential v1" ‖ token)`, constant-time compare | True | `keys/bundle.rs:32-73` |
| Same refusal text for an unknown member and a wrong token | True | `gateway/gateway/workers.rs:68-74`; "revoked" or "expired" is said only after the token matched |
| Verified principal bound to its token hash; a replaced credential ends the old session | True | `workers.rs:81`, `roles.rs:179-210` |
| Credentials are short-lived and revocable and checked live on every request | True at the gateway, imprecise as a control | R1: the worker holding the bundle also holds the store key |
| Argon2id 19 MiB, t=2, p=1, 16-byte salt, constant-time verify, cost bounded on parse | True | `proof/verifier.rs` (`CURRENT`, `derive`, `verify`, `parse`) |
| Bundle written 0600 with `create_new`; read refuses symlink, FIFO, foreign owner, loose mode | True | `keys/bundle.rs:114-201`, `keys/key.rs:71-116` |
| Recovery code is the key plus a 2-byte SHA-256 check, Base32 | True | `keys/recovery.rs:29-95` |
| `store_key_name` is `store-` plus 6 bytes of SHA-256 of the canonical path | True | `keys/source.rs:210-216` |
| A plaintext database at the store path is never adopted without consent | Imprecise | R4 (race between check and conversion) |
| Store files are 0600 and directories 0700 | Mostly true | DB is pre-created 0600 (`connect.rs:271`); partial archive and `.encrypting` files follow umask (R12) |
| "A member name is as strong as the process that typed it ... unless the member holds a worker key bundle" | False | R2 |
| "A hostile process of yours can read a dm ... except text in a sealed label, which stays encrypted" | False | R2: label keys share the key source; the CLI hands them to a typed cleared name |
| "Clearance is also enforced by keys (a sealed label's key is held only by members cleared for it)" (pack, maxim) | Imprecise | True for a bundle's label list; false for the local keystore (R1, R2) |
| Channel push carries a count, a sequence number and a sender, never message text (pack H4, `channel.rs` header) | False | R3 |
| Unix socket 0600, directory owned and not group/other writable, peer uid checked before any byte | True (sub-reader) | `klatch-server/src/daemon.rs:138-152, 230-234, 302-314`, `daemon_peer.rs` |
| Loopback HTTP: non-loopback bind refused; every route needs Bearer and member before anything else; no CORS | True (sub-reader) | `loopback.rs` `check_loopback`; `wire_http.rs:233-241, 318, 350`; `mcp_http.rs:117`; `wire_ws.rs:178` |
| Seats: holder is an unauthenticated string; fence at hooks only; `seat_superseded_by` has no non-test caller; policy fixed at creation | True | `member/identity.rs:487-497`; `store/sqlite/api/members.rs:65`; `store/sqlite/seats.rs:46-59` |
| `do_rewind_wake` only moves the wake cursor backwards; attempt rows hold no message text | True | `store/sqlite/delivery.rs` (`MIN(wake_seq, ?3)`; columns are room, seq, name, numbers and fixed words) |
| Question promotion is authorized by comparing member names | True | `domain/questions.rs:111-134`, `commands/questions.rs:118` |
| Store, sealed values, verifier and digests are symmetric or hash at 256-bit sizes | True | SQLCipher AES-256 and HMAC-SHA512 with a raw 256-bit key; XChaCha20-Poly1305 with 256-bit keys; Argon2id; SHA-256 |
| Public-key exposure is only the Jev client, the experimental TLS listener and release signing | Imprecise | Also the `klatch serve --stdio --ssh-key` path relies on OpenSSH's key exchange (SECURITY.md line 122 calls that route unsupported); it is not in the inventory. `jev-http` is off by default and not in `cli` (`proto/klatch/Cargo.toml` features) |

## Answers to the pack's questions for the reviewer

1. **SQLCipher keying.** The raw hex key via `PRAGMA key`, the SQLCipher 4 defaults, `PRAGMA rekey` and
   `sqlcipher_export` are correctly used. A raw `x'..'` key skips PBKDF2, which is right for a random 256-bit key. I
   found no open path that reads data before keying (table above). WAL and SHM files are page-encrypted by SQLCipher.
   Temp storage is memory by compile flag and by pragma. Gaps: no rollback detection (R5), and unwiped SQL text copies
   (R11).
2. **Sealed-label format.** It is sound as AEAD use: a 192-bit random nonce gives negligible collision risk at any
   realistic volume. The lack of key commitment does not matter here, because one key per label is used and the
   context is fixed by the store. A static key per label is acceptable with the rotation procedure. The weakness is
   key distribution, not the format: the label key sits with the store key and is released by name (R1, R2).
3. **Key custody** (0600 file, Secret Service, legacy Keychain read, `secret-tool` stdin, fallback, recovery code). This
   is acceptable for local-only use against other users, and that is all it can claim. The recovery code is the key
   itself; treating it like the key is correctly stated. The KeePassXC fallback to a file after a hang is a real
   downgrade of custody and is honestly documented.
4. **Admin passphrase.** The Argon2id parameters are fine for an interactive check. Charge-before-check is right. The
   verifier inside the store means anyone holding the store key, which now includes every worker (R1), can replace it.
   That makes the passphrase a gate on the CLI, not on the data. SECURITY.md says this for same-user processes; it
   should also say it for workers.
5. **Credentials.** The construction is sound (256 bits, domain-separated hash, constant-time compare, uniform refusal,
   live check, binding to the token hash). Their value as a control over workers is undone by R1, and over named
   standing by R2.
6. **Local transports.** The Unix socket with a peer uid check and stdio are acceptable. Plaintext loopback HTTP is
   acceptable for a 0.x release only as documented, because any local user can reach it. One residual risk (sub-reader,
   client side): the optional `client-http` and `client-socket` clients send the bearer to whatever listens at the
   configured address without authenticating the server (`client/http.rs:177-188`, `client/socket.rs:18-31`). Another
   local user who binds the port while the server is down, or who owns a socket path in a shared directory, captures
   the token. Both features are off in the shipped binary. Add a server-uid check to the socket client before it sends
   `identify`.
7. **Experimental TLS, CRL and WebSocket.** I did not review them deeply. My advice is to not ship them in the first
   release, or build them only behind a non-default feature, until a reviewer has read `tls.rs`, `tls_bridge.rs` and
   `tls_crl.rs` in full. SHA-1 in `Sec-WebSocket-Accept` is not a security issue.
8. **In-process Keychain use.** Acceptable. It removes the argv and child-process exposure. Not exercised here.
9. **Blocking findings.** None blocks a local-only 0.x on its own. For a release that claims what SECURITY.md now
   claims:
   - fix or restate R1 and R2;
   - fix R3 (a one-line change) and its three documents.

   Before 1.0 or any remote exposure:
   - R1 by architecture (a key-holding daemon, workers without the store key);
   - R2 by refusing typed names that collide with credentialed members;
   - R4 and R5.

   I cannot assign owners or dates.
10. **SECURITY.md honesty.** It is careful about same-user limits in general. It is wrong in the two R2 sentences and
    silent on R1. I would add: "a worker key bundle contains the store key"; "a typed name gets the role, clearance and
    label keys of that name"; and "the channel push may contain a short message" (R3).
11. **Replay and request binding.**
    - **Local.** The bearer model is acceptable for a local-only 0.x release. A per-request nonce or HMAC adds little on
      a loopback or a socket, where whoever can record the traffic can usually also read the bundle, which is a
      same-user threat. The lifetime bound (idle timeout, cap, revoke on reissue) is reasonable as a bound on a stolen
      token. It is not a bound on a worker, which holds the store key (R1).
    - **Before remote exposure (#1061):** never accept the bearer over plaintext; bind the credential to the transport
      (mutual TLS with the token bound to the client certificate, or TLS channel binding); and only then consider
      request MACs, which matter for intermediaries such as a TLS-terminating proxy. The untested cases (WebSocket and
      event-stream replay, ssh forwarding, the unlock window inside `klatch admin shell`) are acceptable for local-only
      use. The ssh forced-key path proves no token, so it should be listed with remote transports, not local ones.
12. **Seat takeover.**
    - "Same user may take over" is consistent with the threat model, but it is close to meaningless as security,
      because the seat is not consulted outside hooks (R7) and the name itself is the authority (R2).
    - The epoch fence does not close impersonation. It closes accidental double use of a name by two hook-driven
      sessions.
    - A takeover gives the taker nothing it could not get by typing the name.
    - Requiring the credential for takeover of seats with memberships would not help, because a typed-name CLI call
      needs no seat.
    - To make seats mean something, the gateway must record the holder session and epoch for the name and check them on
      every write under that name, from hooks, the CLI and the daemon alike. The session id must be validated (R6) and
      should not be trusted as identity.
    - Until then, describe seats as coordination, not security.
13. **Post-quantum posture.** The reading is right for the store, the sealed values, the verifier and the digests:
    256-bit symmetric keys and SHA-256 or SHA-512 are fine. Argon2id is unaffected in any practical sense. The 192-bit
    nonce is fine for a long-lived store.
    - **Public-key exposure:** the Jev client when built with `jev-http` (harvest-now-decrypt-later applies), the
      `klatch-server` TLS listener (ring provider: X25519 and the NIST curves, no hybrid group), and release signing.
      Add OpenSSH (the ssh forced-key path) to the inventory as a dependency klatch relies on but does not choose.
    - **The control:** gating remote transports on a hybrid key exchange (#2834) is the right one.
    - **The larger risk to a long-lived store** is key custody (R1), not quantum computing.
14. **Delivery tracking and questions.**
    - **What the sender learns:** at most whether the recipient acted within 15 minutes, and whether its harness can be
      woken. Recipients are limited to members of the room (`delivery_retry.rs`, `store.members(room)`). Any member can
      open a DM with any member without a grant (SECURITY.md), so any member can probe any other member's
      responsiveness and wake class. `who` probably already shows most of this; I did not confirm that. Clearance is
      not rechecked for a member seated before a label was raised, but the wake pointer carries only counts and a name.
    - **The unauthenticated driver** is acceptable. It only adds attempt rows and moves wake cursors backwards, the
      spacing is 300 seconds per recipient, and it acts for no principal.
    - **Side effect:** sealed bodies in non-DM rooms are never tracked, because the candidate SQL filters on the stored
      ciphertext (`store/sqlite/delivery.rs`, `do_tracking_candidates`). This is a correctness gap, not a leak.
    - **Question promotion by name comparison** is acceptable only at typed-name strength. Make it attribution-aware
      (R8).

## What the pack does not list (the requested extra checks)

- **Injection through room text.** Hook digests flatten and escape hidden characters, and add an "UNTRUSTED DATA" header
  per room (`domain/hook.rs:103-128, 171-174`). The channel push does not escape (R3). A single-line body can still
  mimic digest syntax (`#12 from human: ...`), which is inherent to inline text. A per-message delimiter that a body
  cannot contain would help.
- **Paths and symlinks.**
  - Key and bundle reads use `O_NOFOLLOW` and are judged on the descriptor (true).
  - `scrub_and_remove` opens without `O_NOFOLLOW` after a `symlink_metadata` check. That is a TOCTOU, but only for a
    writer of the 0700 directory (sub-reader).
  - Only the socket's immediate directory is checked (sub-reader).
- **File modes and temp files:** R12. The temp store is memory (verified).
- **Key material in logs, argv and environment:** none found. `KLATCH_IDENTITY_FILE` and `KLATCH_KEY_DIR` carry paths
  only. `Key` and `Token` have redacted `Debug`. Core dumps are disabled (sub-reader, `main.rs:510-515`).
- **TOCTOU on key and store files:** R4 is the one that matters.
- **SQL built from strings:** none injectable (sub-reader, with spot checks of the `ATTACH` sites).
- **Panics and integer overflow from untrusted input:** none found in `sealed.rs`, `recovery.rs`, `bundle.rs`, the wire
  decoders or the HTTP parser. `Content-Length` is capped at 12 digits and `Transfer-Encoding` is refused (sub-reader).
  I did not exhaustively check `domain/screen`.
- **DoS by a same-user or other-user process:** R9 and R10. A same-user process can also hold all 32 daemon slots,
  because there is no idle close after the first frame (sub-reader, `daemon.rs:25-29`).
- **Store format downgrade:** a newer schema is refused (`connect.rs:349-353`). Plaintext is refused without consent,
  except for R4. A rollback to an older encrypted copy is accepted (R5).
- **`unsafe`:** all non-test uses are thin libc calls (sub-reader list: `poll`, `getpeereid` or `SO_PEERCRED`, `umask`,
  `setrlimit`, `geteuid`, `sigaction`, termios in `proof/tty.rs`). One informational point: `umask` is changed
  process-wide in `daemon.rs:230-232` while other threads run, which can only tighten modes.

## Not covered

- Remote transports, by scope: the mutual TLS listener, CRL handling, WebSocket and SSE beyond the auth-first check.
- The macOS Keychain code path and the Linux `secret-tool` protocol in detail; no Linux container run.
- `proof/tty.rs` and `proof/mod.rs` (terminal identity, lockout files, unlock window) beyond the verifier.
- `domain/screen` (screening) and the PII scanner, beyond sampling for panics.
- The release signing chain, by scope, and the benchmark harness.
- Dynamic testing of any kind: no build, no cargo test, no fuzzing, no Kani, no mutation run. Every finding is from
  reading code at the commit named above.

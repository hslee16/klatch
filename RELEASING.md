# Releasing

How a release is made. The workflow is `.github/workflows/release.yml`; the rules are in [VERSIONING.md](VERSIONING.md).
Publishing needs the maintainer: the `release` environment approval in GitHub Actions, and the approval of the staged
npm version on npmjs.com with a security key. Nothing here can be done by an agent alone, by design. Which account owns
which registry name, and how a second maintainer takes one over, is in [OWNERS.md](OWNERS.md).

## 1. Pick the number and bump every place it lives

One release is one number, spelled three ways (`0.1.0-dev.2` for the crate and npm, `0.1.0.dev2` for PyPI, tag
`v0.1.0.dev2`). Change all of these in one pull request:

- `proto/Cargo.toml` (the workspace version) and `proto/Cargo.lock` (`cargo build` updates it)
- `clients/python/pyproject.toml` and `clients/python/package/wheel_init.py`
- `clients/typescript/package.json` and `clients/typescript/package-lock.json`
- `CHANGELOG.md`: put the entries under the new version and date: the Unreleased entries, plus what
  `release/changelog-fragments.sh collect` prints (then delete the files in `changelog.d/`)
- `DESIGN.md`: run `release/design-fragments.sh assemble`; it appends the fragments in `design/items/` as the next numbered
  items in ticket order and deletes them. It prints the number each ticket got (keep that output in a file for
  `release/renumber-refs.sh`, below)
- `RESEARCH-NOTES.md`: run `release/research-fragments.sh assemble`; it appends the fragments in `research/notes/` as the
  next numbered sections in ticket order and deletes them. It prints the number each ticket got (keep that output too)
- References: run `release/renumber-refs.sh MAPFILE`, where MAPFILE holds the two assemble outputs (`... 2> map.txt`,
  appended for the second). It rewrites every "design item for #T" to "design item N" and every "research note for #T" to
  "research note section N" in the tracked files (not release/, target/, node_modules or `*.jsonl`; `git add` a new file
  first, so untracked checkouts under `.claude/worktrees/` are left alone), prints each change, and
  fails without changing anything if a referenced ticket has no item or section. Run it before collecting the changelog
  entries, so those carry the numbers. Afterwards no "design item for #" or "research note for #" with a number remains
- `README.md`: the version in the `cargo install` line and the pre-release notice
- `VERSIONING.md`, if the protocol or store schema version changed

Rehearse the assembly first, on a throwaway copy that never touches the tree: `release/rehearse-assemble.sh` runs the
DESIGN and RESEARCH assemble steps, `release/renumber-refs.sh`, the changelog collect and `check-versions.sh` on a copy,
prints each renumbered reference, the diff stat, the changelog entry count and the "design item for #NNN" and
"research note for #NNN" references that still need a number (none unless a step failed), and removes the copy. It exits non-zero if any step fails.
Add `--check-tests` (#1286) to also run, on the assembled copy, the checks that assembling breaks: the workspace version in
`proto/THIRD-PARTY-LICENSES.txt` (regenerate it with `proto/check-notices.sh --write` at every bump), the `release_scope_docs`
and `negotiate` cargo tests, and the `release/test-*.sh` shell tests. It is slower, so it is off by default. It builds in a fresh
cargo target directory per run (removed afterwards; `REHEARSE_TARGET_DIR` overrides and keeps it), because a shared one reruns a test
binary built for the previous copy (#1292), so expect a full build each time.

Run `release/check-versions.sh`; CI runs it on every pull request, and each registry job repeats the check against the
tag, so a mismatch stops the release before anything is published.

What the 0.2.0-alpha.2 prep ran into, so check these before opening the pull request:

- Assembling deletes the fragment files, so a document or test that cites `design/items/N-name.md` or
  `research/notes/N-name.md` by path then points at nothing (the reviewer pack test `security_review_pack` failed on
  this). Cite the numbered item in `DESIGN.md` instead. `rehearse-assemble.sh` does not catch it; the full test run does.
- `renumber-refs.sh` fails when a "design item for #T" or "research note for #T" names a ticket that was assembled in an
  earlier release (it has no fragment now). Point those at the existing number by hand, in the fragments and in the tree.
  One research fragment can carry several tickets (the note for #210 also holds #246 and #273).
- The new fragments are checked by `release_scope_docs`, which forbids phrases such as "nothing is built" in
  `DESIGN.md`. Reword the fragment text, not the test.
- CI stops at the first failing test, so run the whole `klatch` crate locally (`cargo nextest run -p klatch
  --no-fail-fast`) before you push the prep, not just the tests named above.

### Coordination bench

Before tagging, record on the release epic whether the full coordination bench suite ran for this version, or why not. A
real-agent run needs the owner's budget approval. What goes in the release notes and how a regression is handled are in
[experiments/coordbench/GATE-POLICY.md](experiments/coordbench/GATE-POLICY.md) (#1379). A confirmed regression does not block
a release automatically: list it in the release notes with a ticket, and record the owner's decision on the release epic.
No threshold exists until the M0 baseline (#1380).

## 2. Merge, tag, approve

1. CI green, merge to `main`. Before tagging, run both manual workflows on `main` and wait for them to pass:
   `Min Rust` (`gh workflow run min-rust.yml`), which builds with the declared `rust-version` (#2176), and `Release dry
   run` (`gh workflow run release-dry-run.yml`), which runs the real build half of a release, including the smoke test of
   the built binaries, for all six targets. Nothing else runs either. Both found a real fault in the 0.2.0-alpha.2
   release: a test using `str::floor_char_boundary` (unstable before Rust 1.91) broke the build on the declared 1.89, and
   the smoke test in `build-release.yml` still expected the old `klatch --version` line without the commit (#1651). Both
   showed up only after the tag, one of them in a failed release run. A failure found before the tag costs a pull
   request; found after it, a deleted tag and a new run.
2. Create a GitHub **pre-release** (while every version is a pre-release) with the tag `v<PyPI spelling>`, from `main`.
   The release body is the output of `release/release-notes.sh <version> > notes.md` (the scope sentence, the macOS
   quarantine note, the supported platforms, the known limits from SECURITY.md "What is not protected" and the open rows
   of the authorization audit, the out-of-scope list, the install and verification commands); pass it with
   `--notes-file notes.md`. Edit `release/RELEASE-NOTES.template.md` to change the fixed text.
3. In Actions, open the run and approve the `release` environment once: it covers PyPI, npm staging, crates.io and the
   binaries. A crates.io version can never be retried, so read the build jobs first.
4. On npmjs.com, Staged Packages, approve the new `@klatch/client` version with your key.

If a job fails, rerun one registry with the manual trigger (`Run workflow`, a tag and a target of `npm`, `crates` or
`binaries`); a run started by a release uses the workflow file as it was at the tag. A published PyPI or crates.io
version is not republished: bump to the next number.

Run the manual trigger **from the tag**: choose the tag under `Use workflow from`, or
`gh workflow run release.yml --ref <tag> -f tag=<tag> -f target=<target>`. A run from `main` or any other ref is refused
before anything is built (#2404), so what is published is always the tag's commit and provenance names it. This also
means the retry uses the workflow files as they were at the tag: if the fix has to be in a workflow, release the next
number. A tag made before this rule holds workflow files without the check, so check the ref yourself when you retry it.

**A run that failed before the `release` environment was approved published nothing.** Then the same number may be used
again: fix the fault in a pull request, merge it, re-run `Min Rust` and `Release dry run` on `main`, delete the GitHub
release and its tag (`gh release delete <tag> --cleanup-tag --yes`), and create the release again at the new `main`.
First check that no registry has the version (`npm view @klatch/client@<version>`, the PyPI project page, crates.io); if
any does, go to the next number instead, as above. 0.2.0-alpha.2 was released this way.

## 3. Verify

- PyPI shows the version with an sdist, a pure-Python wheel and four platform wheels; `pip install klatch==<version>`
  imports, and `pipx run klatch==<version> --version` (or `uvx`) prints the version line.
- npm shows it as `latest` with provenance; crates.io shows it with the trusted publishing data.
- The release has the six archives, six SBOMs, `install.sh`, `SHA256SUMS` and `SHA256SUMS.sigstore.json`. Check one
  with the commands in [SECURITY.md](SECURITY.md) ("Verifying a download").

`release/verify-published.sh [--report FILE] <version>` runs the public-side checks of this list in one go and prints
PASS, FAIL or SKIP for each: PyPI (the JSON API, with its files), npm (version, `latest`, provenance), crates.io (present, not
yanked), the GitHub release (published, a pre-release, all six archives, six SBOMs, `install.sh`, `SHA256SUMS` and its
signature, through REST), the tap formula on `main`, and a clean install from PyPI into a throwaway virtual environment
that runs `klatch --version` and `klatch-server --help`. It needs no credential. `--report` writes the results as
markdown to paste on the release epic. It does not check the cosign signature or provenance of an archive (use the
SECURITY.md commands on a download) or the tap pull request's CI. The `tap-formula` and `tap-drift` checks read the formula
over the REST contents API, which shows a tap merge at once (they used to read `raw.githubusercontent.com`, which served the
old formula for about five minutes, #2765). The `pypi` check reads the PyPI JSON API, which already lists the files when
`pip index versions` does not; the clean install still goes through pip, so `install-klatch` and `install-klatch-server` can
fail in the first minutes after the publish job ends, and the script then says so and to run it again before calling the
release failed. `npm-version` can fail too, until the staged package is approved on npmjs.com.

**The Linux install rehearsal (#1253).** After publishing, `release/linux-install-rehearsal.sh <version>` installs the published
packages in fresh Docker containers by each Linux method of the README (pipx, `install.sh`, cargo), runs the quickstart,
`klatch doctor`, an admin act and UNINSTALL.md, and prints PASS or FAIL per step. It needs Docker and the network and passes
nothing of your machine into the container. `--dry-run` prints the commands. It reads `install.sh` from `main`, as the README
does. macOS (brew, `install.sh`, Keychain) is by hand.

## 4. Homebrew

The formula in `hslee16/homebrew-klatch` (`Formula/klatch.rb`) needs the four download URLs and the four
SHA-256 values from the release's `SHA256SUMS`, plus the `klatch-server` install and test lines. Do not edit it by hand:
download `SHA256SUMS` from the release, check out the tap, and run

```
release/bump-formula.sh --patch bump.patch --pr-body bump-pr.md <version> SHA256SUMS <tap-checkout>
```

The formula has no `version` line: the version comes from the URLs, and `brew audit --strict` (which the tap CI runs) fails a line that
repeats it (#1297). The bump removes the line if there is one.
It rewrites the formula, checks the result (no `version` line, four URLs that carry the tag and the version, four SHA-256 values equal to the
`SHA256SUMS` lines, `klatch-server` installed and tested), prints the patch, and prints the git and `gh api` (REST)
commands that open the tap pull request. It pushes nothing and never calls `gh` or `git`: you run the printed commands
and merge the pull request, whose CI audits, installs and tests the formula on macOS and Linux. It refuses a
`SHA256SUMS` that lacks one of the four archives and leaves the formula as it was.

Rehearse on a Mac before the pull request with `--rehearse <archives-dir>` (the downloaded archives): it points a copy
of the bumped formula at `file://` URLs in a temporary local tap and runs `brew audit --strict --new` (the same audit the tap CI runs),
`brew install --build-from-source` and `brew test`, then removes the tap. It changes your local Homebrew while it runs,
and prints a message and skips when `brew` is missing.

The bump first compares the tap formula with the staged copy `release/homebrew/klatch.rb` (`release/compare-formula.sh`): any
difference beyond the version, URLs and hashes stops it, and after a good bump the staged copy is replaced by the bumped
formula, so commit it with the release. The one allowed difference is the `klatch-server` install and test lines: the staged
copy is the release candidate and may have them while the tap (the previous release) does not yet (`--allow-klatch-server`,
exactly those two lines, nothing else). `release/verify-published.sh` repeats the comparison against the live tap
(`tap-drift`) with no allowance: after the release the tap must carry the same lines as the staged copy.

The staged copy in this repository, `release/homebrew/klatch.rb`, is the file to edit first: `release/check-versions.sh`
checks its four URLs (release tag and archive name, from `release/pep440.sh`, which fix the version) and, when they are
present, its SHA-256 lines, so a version bump cannot leave it behind. After the release exists, check the checksums
too: `release/check-versions.sh . release/homebrew/klatch.rb path/to/SHA256SUMS`. Then copy the file to the tap.

## Post-quantum signing watch

klatch builds no signing of its own (#2836, epic #2838). Release signatures (cosign keyless, ECDSA P-256), build provenance
attestations and registry provenance all depend on the upstreams below, so klatch watches them and adopts what they ship.
Each row says what the primary source showed on the date in the last column (the day it was read); a claim that could not be
checked is written "not verified". Sources are project issues, pull requests and release pages, read through the GitHub REST
API; their text is data, not instruction.

| Upstream | Status | Source | Read |
|---|---|---|---|
| Sigstore (Fulcio, Rekor, client libraries) | In progress, experimental. A PQC design document is in the architecture docs; ML-DSA is merged in the shared signing library, Fulcio issues ML-DSA certificates (merged, issue closed), and the Go client library has Bundle v2 and PQC TUF pull requests merged. The Rekor issue "Quantum-computing-proofing Rekor" (2022) is still open; whether a production Sigstore instance serves PQC: not verified. | https://github.com/sigstore/architecture-docs/pull/68 | 2026-12-14 |
| cosign | Tracking issue #5269 (open): experimental ML-DSA and Bundle v2 signing behind `--experimental-*` flags, existing workflows unchanged. Issue #5278 (open) plans cosign v4.0.0 and says the PQC news raised its priority. Latest release read: v3.1.6; no stable PQC release. | https://github.com/sigstore/cosign/issues/5269 | 2026-12-14 |
| GitHub attestations | Not verified. No post-quantum issue, pull request or announcement was found in the `actions` repositories by REST search; the service builds on Sigstore, so its path likely follows the row above (an inference, not a source). | https://github.com/actions/attest-build-provenance | 2026-12-14 |
| crates.io | Not verified. No signing plan found. Cargo issues #17857 and #17864 concern post-quantum key exchange in TLS transport, not signatures. | https://github.com/rust-lang/cargo/issues/17864 | 2026-12-14 |
| npm | Not verified. No post-quantum issue found in the CLI repository; npm provenance rests on Sigstore. | https://github.com/npm/cli/issues | 2026-12-14 |
| PyPI | Not verified. No post-quantum issue found in the warehouse repository; PyPI attestations rest on Sigstore. | https://github.com/pypi/warehouse/issues | 2026-12-14 |
| Homebrew | Not verified. No post-quantum signing issue found; the klatch tap pins SHA-256 checksums, which are not a quantum-vulnerable signature. | https://github.com/Homebrew/brew/issues | 2026-12-14 |

### Review and adoption

At each release, before tagging, open every link in the table again and search each upstream repository for the terms
post-quantum, PQC and ML-DSA. Update the Status and Read columns. A link that moved, or a claim you cannot verify, becomes
"not verified". Note whether cosign has a stable release with PQC signing and whether `SHA256SUMS.sigstore.json` could be
produced in that form, and record the outcome on the release epic. Adopt an upstream path as soon as a stable one exists
and every verifier named in SECURITY.md (Verifying a download) can check it.

Adoption condition. klatch dual signs releases with its own ML-DSA or SLH-DSA key only if no upstream path exists by the
first stable release (not a pre-release). Then the owner decides, because it adds a key to custody and a new dependency.
Until then klatch writes no signing code.

## Rolling back

Nothing published is deleted. A bad release is **replaced by the next number** (see VERSIONING.md) and the bad one is
marked so people stop picking it. In this order, so that nobody new is steered to it while you work:

1. **GitHub release.** `gh release edit <tag> --draft` hides it (the installer finds the newest release through the
   public list, so a drafted release is no longer found). To remove one bad file: `gh release delete-asset <tag> <name>`.
   Do not delete the tag while a registry version points at it. Build provenance attestations stay; they are true
   statements about the files they name.
2. **crates.io.** `cargo yank --version <version> klatch` stops new dependency resolutions; projects that already
   locked it keep working. `cargo yank --undo --version <version> klatch` reverses it. It needs an API token with the
   `yank-version` scope (create one at crates.io/settings/tokens, use it, revoke it): trusted publishing only publishes.
3. **PyPI.** On the project's release page choose **Yank release** and give a reason: pip skips a yanked version unless
   it is pinned exactly. Deleting a release is possible but cannot be undone, and the file names are never reusable.
4. **npm.** `npm deprecate @klatch/client@<version> "<reason>"` (npm asks for your security key): the version stays
   installable and prints the reason. A version that is staged but wrong is rejected on npmjs.com (Staged Packages)
   instead of approved.
5. **Homebrew.** In `hslee16/homebrew-klatch`, `git revert` the commit that bumped the formula and open a pull request,
   so the formula points at the previous good release again.

**Who is told.** There are no known users of the pre-releases, so today that is the maintainer. A security problem
goes through a private security advisory (see SECURITY.md), published when it is fixed; the written advisory process
waits for the outside review (#438).

**Not yet exercised.** Some of these steps have been run and some have not.

Rehearsed on 2026-11-22 (#576), against the already published 0.1.0-dev.2 (no new version number spent), reversible steps only:
the GitHub draft release (created, read back as a draft, deleted), `cargo yank` and `cargo yank --undo` (the API showed yanked
False, True, False), and `npm deprecate` with a message and then with an empty message (`npm view` showed the message, then
nothing). `gh release delete-asset` was also used earlier, on the v0.1.0.dev1 test release on 2026-11-14.

Not rehearsed: the PyPI yank and un-yank, and the Homebrew tap revert. They are written from each tool's documented behaviour.
The owner accepted this risk on 2026-12-03: the risk is low, and both are written out step by step in
`release/rollback-rehearsal.sh`, which prints them for you to do by hand.

Finding from the rehearsal: the npm deprecate step needs the owner's one-time password or security key, so it cannot run
unattended. The owner runs that step (deprecate, and the undo) in a terminal logged in to npm.

**The rehearsal (#576).** `release/rollback-rehearsal.sh <version>` prints, for a version, the exact command of every
step above and runs nothing (the default). `--execute` runs the reversible steps
against a throwaway pre-release such as `0.2.0-alpha.9`: it creates and deletes a draft release and yanks and un-yanks the crate.
It needs `GH_TOKEN` and `CARGO_REGISTRY_TOKEN` in the environment, typed by you at run time and never stored; it refuses without
both, and refuses a version that is not a pre-release. The crates.io token needs the `yank-version` scope even though releases use
trusted publishing, because trusted publishing covers publishing only. npm is by hand (#1295): `npm deprecate` needs a one-time
password, so the script never runs it. It prints the two commands (deprecate, then remove the deprecation) for you to run in a
terminal where you are logged in to npm, and npm asks for the one-time password there; the script never takes a password from the
environment or an argument. The PyPI yank and the tap revert are printed for you to do by hand too (PyPI has no command for a yank).
Revoke the tokens afterwards.

What is permanent, whatever the rehearsal does: the throwaway version number is used up on crates.io, npm and PyPI
(published numbers are never given back, and PyPI file names are never reusable), so rehearse on a number you can spare.
Everything the script runs is reversible apart from that.

## The dry run

Run by hand: **Actions, Release dry run, Run workflow**, before a release or after changing how one is built. It runs
the whole build half of a release: the same `build-release.yml` that `release.yml` calls, for the tag the version files
name. It builds the Python package and the four platform wheels (and runs `twine check` on them), the npm package
(packed and installed in a clean directory), the crates.io package (verified by building the packaged crate) and the
binaries for all six targets with their SBOMs. It publishes nothing and holds no credential.

It does not run on pull requests: CI is kept light on purpose (see CONTRIBUTING.md).

**It cannot rehearse** the uploads to PyPI, npm and crates.io, the build provenance attestations, the cosign signature
and attaching files to the release: those need the real release and the maintainer, and run only in `release.yml`.

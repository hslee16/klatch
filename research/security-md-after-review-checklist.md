# Checklist: what changes in SECURITY.md after the external review (#438)

A list of exactly which parts of `SECURITY.md` change when the external review (#167) is done, so the person who writes
the final text has the whole job in front of them. SECURITY.md moves from a working draft (it says it is reviewed
later, names no support window and has no advisory process) to what the project promises.

**This document does not write the final promises.** It names the parts, says what each part changes from and to, and
says which decision or piece of evidence each needs. Writing the final text before the review would promise what the
review may change (the note on #438, 2026-11-21). Nothing here is a commitment, and no wording below is for pasting
into SECURITY.md.

How to read it: a quoted phrase marked `SECURITY.md: ...` is text that is in SECURITY.md today; the document test
(`proto/klatch/tests/security_md_after_review_checklist.rs`) fails if a quoted phrase stops being there, so the
checklist cannot point at text that was reworded or removed. It also fails if a path cited here does not exist.

## Preconditions

Do not start the final text until all of these hold.

1. The review for #167 is finished and written down, and every finding is a GitHub issue with a severity.
2. Every high finding is fixed and released (the done-when of #167). Medium and low findings each have a disposition.
3. The owner has recorded the decisions in the next section on #438.
4. The 1.0 gate (epic #152) is the point at which this text becomes a promise; the local-only 0.x pre-release ships
   before it with the draft, labelled as such (owner decision 2026-12-05).

## Decisions the owner records first (none is made here)

| Decision | Today | Ticket |
|---|---|---|
| Supported versions, and how long a fix is backported | newest release only, "the current practice and not a policy"; pre-1.0 policy recorded on #460 (2026-11-22) as newest release only; nothing is decided for 1.0 or later | #460 (closed) |
| The response targets, if any (time to acknowledge, time to a fix) | none stated; do not state one the project cannot keep | #438 |
| The disclosure rule (how long a reporter waits, when an advisory is published) | an advisory is published when the fix is out (`RELEASING.md` "Who is told") | #438 |
| Which registries get an advisory and by what route | not written; see the advisory section below | #438, #417 |
| Whether a project email address is added | none; GitHub private vulnerability reporting only (decision 2026-11-14) | #423 (closed), #421 |
| The disposition of each open same-user limit (accept, fix, defer) | documented known limits | #371, #1261, #1581, #2198, #2219 |

## The parts of SECURITY.md that change

### 1. The opening paragraph

- Today: `SECURITY.md: with **no outside security review**` and `SECURITY.md: Do not put sensitive data in it.`
- Changes to: a statement of what was reviewed, by whom, when and at which commit, with a link to the published review
  or its summary; the "not for sensitive data" line is kept, dropped or narrowed only as the owner decides after the
  findings, and only for the scope the review covered.
- Needs: the review report; the scope the reviewer actually covered (local only, or also the mutual TLS listener and
  the WebSocket route).
- Also changes with it: the words "pre-release", "not a 1.0" and "local-only" in the same paragraph if the release that
  carries the final text is no longer a pre-release.

### 2. The supported-versions sentence becomes a section

- Today: `SECURITY.md: Supported versions: the newest release only, the current practice and not a policy (#460).`
- Changes to: its own heading ("Supported versions" or similar) that states which versions get fixes, how long a fix
  is backported, and what happens to a version that falls out of support, in the project's own words after the decision.
- Needs: the decision above. Until 1.0 the recorded answer is newest release only.
- Same text appears in `README.md` ("Supported versions:" paragraph) and in `VERSIONING.md`; change them together.

### 3. Reporting a problem

- Today: `SECURITY.md: ## Reporting a problem`, with `SECURITY.md: Use **Report a vulnerability** on the Security tab` and
  `SECURITY.md: There is no project email address yet.`
- Changes to: the contact stays GitHub private vulnerability reporting (the decision on #423); add what a report should
  contain, what the reporter can expect next (only what the owner decides to promise), and how credit is given.
- Needs: the response and disclosure decisions above; confirmation that private vulnerability reporting is still
  enabled on the repository on the day the text is published; whether an email address exists by then (#421).
- `OWNERS.md` says who can publish, yank or fix a release; keep the two consistent.

### 4. A new advisories section

- Today: nothing. `RELEASING.md` says a security problem goes through a private security advisory "published when it
  is fixed; the written advisory process waits for the outside review (#438)".
- Changes to: a section that says how an advisory is published for each place the software is distributed. The
  ticket names GitHub security advisories and RustSec for the crates, and PyPI and npm advisories for the clients. The text for each says who files it, what it contains (affected versions, fixed version, severity, a CVE
  id where one is requested) and when.
- Needs: the registry accounts and ownership of #417 (closed; recorded in `OWNERS.md`); for each ecosystem, a check by
  the person who writes the text of how that ecosystem receives an advisory today (RustSec, PyPI and npm each have
  their own route, which is to be confirmed on the day and not assumed here); a dry run of one
  advisory end to end on a throwaway repository or a draft advisory before the text claims a process.
- Related: yanking a bad release is documented in `RELEASING.md` (the crates.io yank token of #1295); the advisory text
  should point to it and not repeat it.

### 5. A new section for the review and its findings

- Today: nothing; the draft says only that a review is planned.
- Changes to: a short section or a link that states the findings and their dispositions: for each, the ticket, the
  severity, and one of fixed (in which version), accepted limit (and why), or deferred (with the condition).
- Needs: the finished findings list. Every high finding must read "fixed" with a version; do not list one as accepted
  without an owner decision recorded on its ticket.

### 6. What is protected (every bullet re-checked against the findings)

- Today: `SECURITY.md: ## What is protected`, with bullets for at rest, keys, administering and the keystore, crash
  output, on the wire, human proof, in code, no telemetry, and `klatch-server`.
- Changes to: each bullet is confirmed as written, corrected, or weakened according to the findings. A bullet that
  the review contradicts must change before the text becomes a promise.
- Needs: for each bullet, the finding numbers that touch it, or a note that none did. The reviewer pack for #167 lists
  the code and tests behind each bullet.
- The experimental labels: `SECURITY.md: experimental and unreviewed` (the mutual TLS listener and the WebSocket
  route) must change if the reviewer covered them, or stay if not. Keep the wording equal to what was reviewed.
- The KeePassXC limit (`SECURITY.md: Known limit, KeePassXC`, #2219) and the macOS key-file text (#371) are re-read
  against the review's findings on key custody.

### 7. What is not protected

- Today: `SECURITY.md: ## What is not protected (read this)`, starting with the hostile same-user process.
- Changes to: the accepted limits keep their place and gain the review's wording where the reviewer disagreed or added
  detail; each ticket that records a limit (#371, #1261, #1581, #2198, #2219) is closed with a pointer to the final
  text or stays open with a reason.
- Keep the heading text unchanged: `release/release-notes.sh` reads every bullet of this section into the release notes
  and stops with an error if the heading is missing (`release/test-release-notes.sh` checks it).

### 8. Known limits of the source guards

- Today: `SECURITY.md: ### Known limits of the source guards`.
- Changes to: add or remove limits according to findings about the guard tests (the telemetry and network scans, the
  authorization audit); say plainly which are tripwires and which are proofs (none is a proof).

### 9. Parts that stay as they are unless the findings say otherwise

- `SECURITY.md: ## Verifying a download` (build provenance and signed checksums), unless the release process changes
  or macOS signing (#424) lands.
- `SECURITY.md: ## Channel-safety screening` and its measured miss rates, which are a product measure outside the
  review's scope unless the reviewer took them on.

## Other files that change in the same pull request

Each of these says something that stops being true when the review is done; change them with SECURITY.md, not later.

- `README.md`: the pre-release banner and the "no outside security review" lines, the list of things still to do
  (it names #167, #438 and #460), and the "Supported versions" paragraph.
- `VERSIONING.md`: the paragraph that ties pre-releases to the zero trust release gate.
- `RELEASING.md`: the "Who is told" paragraph that says the written advisory process waits for the review.
- `OWNERS.md`: who may publish an advisory, and the registry accounts it records.
- `release/RELEASE-NOTES.template.md` and `release/release-notes.sh`: the release notes carry SECURITY.md's "What is
  not protected" bullets and a pointer to it; `release/test-release-notes.sh` pins that.
- `proto/klatch/tests/release_scope_docs.rs`: pins the phrases "local-only pre-release", "not a 1.0", "outside
  security review" and "newest release only" in the user documents. A change of scope changes this test with it; write
  the new test first and watch it fail.
- `proto/klatch/tests/crypto.rs`: its header says nobody outside the project has reviewed the crypto code.
- `DESIGN.md` section 23 (requirement R40, the release gate): change by a design fragment under `design/items/`, never
  by editing DESIGN.md directly. The research record of the review goes in a research note fragment.
- Tickets: close #167 and #438, then update the epic #152, in that order; #167 is the last ticket closed before release.

## When it is done

- [ ] Preconditions hold.
- [ ] The owner's decisions are on #438.
- [ ] Each numbered part above is rewritten, or recorded as unchanged with a reason.
- [ ] The other files in the previous section are updated in the same pull request.
- [ ] `release/release-notes.sh` still builds the notes from the new SECURITY.md.
- [ ] A pull request, not a push to main; the gate passes.

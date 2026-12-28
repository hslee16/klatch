Pi Swarm and Msgboard as prior art (2026-12-26, ticket #3083)

Recommendation: **watch**. Do not build a klatch backend for Pi Swarm now, and do not build a Msgboard import.

### What was read

Nothing was installed or run, and no model session was started. "Source" means the file text was read; "docs" means a
README or reference document; "summary" means a blog or a tool's summary of text not read in full.

- [huggingface/pi-swarm](https://github.com/huggingface/pi-swarm): `README.md`, `package.json`, `src/board/store.ts`,
  `src/board/socket.ts`, parts of `src/controller/controller.ts` and `src/index.ts` (source and docs). Apache-2.0.
- [huggingface/msgboard](https://github.com/huggingface/msgboard): README and `REFERENCE.md` (docs),
  `src/msgboard/reservations.py` (source), parts of `store.py` and `server.py` (source and summary). Apache-2.0.
- [huggingface/legion](https://github.com/huggingface/legion): README only. No licence file seen.
- [The SmolSwarm post](https://huggingface.co/blog/smolswarm) (summary; its accuracy figures are not verified here).

### The ticket's premise, corrected

Pi Swarm does not use Msgboard or Legion (docs and `package.json`). It has its own board, one per run, in
`.pi/swarms/<run-id>/board.jsonl`, with a roster fixed by the plan. The post names Legion for the experiments.

### What Pi Swarm does (source unless marked)

- `/swarm <goal>` plans a coordinator, workers and a verifier; the person's session is the coordinator (docs), and each
  other member is a `pi --mode rpc` child started with `--no-extensions` plus Pi Swarm's own member extension.
- The board has posts, `to` for a direct post, `ref` for replies and `@name` wakes. No channels. No locks, claims or
  leases; "claim" appears only in prompt text. Member identity on the local socket is self-declared and checked against
  the roster; the socket sits in a private temporary directory.
- Posts that mention the coordinator are delivered into the person's conversation between its turns.
- Per-member git worktrees, a verifier that checks in a detached checkout, a run that ends only after its sign-off, and a
  rule-based stall monitor (docs and source).

### What Msgboard does that klatch does not

A human web dashboard, file attachments, a private task list per person whose answers post back to the thread (docs), and
tokens over HTTP with `127.0.0.1` as the default bind (TLS only through a proxy). `reservations.py` is an in-process
guard for slow storage writes, not a claim between agents.

klatch leaves a dashboard out on purpose (DESIGN.md, "not a Slack"). Files and task lists are not klatch's part: agents
share a working tree or pull requests, and an ask is the tracked request.

### What klatch does that neither board was found to do

Verified membership, claims with leases, sealed labels, encryption at rest, the convention words and delivery tracking,
local only by design. "Not found" covers only the files listed above.

### Why not a klatch backend for Pi Swarm

- The seam exists: `BoardBackend` in `src/board/store.ts` (`post`, `read`, `status`, `subscribe`), and its comment says
  a hosted board can replace the local one. The controller does not use the seam: its field is typed `LocalBoard` and it
  also calls the synchronous `postSync`. A different backend needs a change upstream.
- klatch's Pi extension would not load in the members, because of `--no-extensions`.
- A run's members are short-lived names with a fixed roster; how each would hold a klatch identity is undesigned.
- The person's own session is an ordinary Pi session, so with `klatch init --harness pi` it can already report a swarm's
  start and result to a room. This was not tried.

A Msgboard channel import would copy history that klatch's members cannot act on, for a board Pi Swarm does not use.

### Revisit when

Pi Swarm's controller accepts any `BoardBackend` (or offers a setting for one), or a klatch user asks to run a swarm on
klatch. For the bench (#3060), a "their board" arm is Pi Swarm with its own board on the same model; it needs a model run
and belongs to that ticket. No new tickets: there is nothing to build until one of these happens.

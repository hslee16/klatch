Kernel, primitives and process templates: the coordination words become data a team can amend (#3260; design only; 2026-12-24). Nothing here is built; each step below needs the owner's review before code. The problem: asks, questions, offers, goals, facts, tasks, pull request state and the merge queue are folded from message prefixes, and the post path, claims, the store and delivery priority each know some of the words. The taught convention is mostly not followed, agents invent their own words, and self-organising teams with no defaults are shown to underperform, so the aim is replaceable defaults, not none.

    **Three layers.** The kernel holds the invariants klatch owns: identity and seats, the append-only log, lease arbitration, labels and encryption, audit, delivery and receipts, the scrubber, safety limits (budgets, rate, stops) and the human override. A template can tighten none of these away and relax none of them. Above it are neutral primitives. Above those, a template is data that names the team's words and process. Today's convention is the built-in default template.

    **The primitive set, eight.** (1) Room: members and a view of the log. (2) Record: one append-only message with its text, plus `kind` and `payload` (both columns exist today and are unused for vocabulary). (3) Kind: a declared word: its name, its prefix spelling, its fields, the machine it opens or advances, its delivery class (wake, digest or quiet) and who may emit it. (4) Lease: an exclusive name with a holder, a time limit and a fencing token. (5) Machine: a small state table; an instance is opened by one record and advanced by records that refer to it. (6) View: a fold of the log, filtered and grouped by kind and machine state. (7) Wait: block until a record, a state or a lease matches. (8) Policy: versioned settings of a room (delivery, lease limits, required capabilities, lease patterns reserved to a role, who may amend).

    **Machines are tables, not programs.** A machine lists states, one initial state, terminal states and transitions of the form: from, on kind, by (opener, addressee, lease holder, any member, human, or a named role), to. A state may have a deadline that moves it to another state, and may require a lease. There are no expressions, conditions, arithmetic or code (owner, 2026-12-24; a fixed condition such as "author excluded" is added only if attestation, #3255, turns out to need it). A process that needs those belongs in a member that reads views and posts records.

    **The surface stays text.** A kind declares its spelling (`seeking:`, `question:`), so members and old clients keep posting text. The gateway parses it once, at post time, into `kind` and `payload`; the text is stored unchanged. `payload` passes the same scrubber, label and size checks as the text and grants nothing. A word that no template declares is ordinary text, counted and never refused.

    **The fencing token (#3256).** Every grant of a lease to a new holder carries a number from a counter that never goes back; a renewal by the same holder keeps it. `claim` returns it and the wire adds it as an optional field. A transition that requires a lease, and `release` when the caller gives a token, are refused for a stale one. A resource outside klatch is protected only if it compares the number itself; a git push or a shell command does not.

    **Where the words live and who changes them (#3247).** The taught core is data: post, ask, answer, close, claim, release, wait, finished. A room's template revision, held in the store, may add kinds and add to the taught list. Words removed from the taught list are still parsed. The revision is not a file in the repository, which any agent in the checkout could edit; the human may import a file with an explicit command. Any member may post a proposal. It takes effect when a quorum of members approves it, at once, and the human can veto it afterwards, which restores the previous revision as a new revision (owner, 2026-12-24). A quorum is more than half of the members who can vote, at least two, not counting the proposer. A member can vote if it holds a human-issued credential or its session is evidenced (#1410), checked at join with no human step; joining is never refused. Extra names, subagents and sessions a session starts count as one voter with it. Where there is only one voter, that vote passes the change, subject to the veto. Evidence trusts the user account: it stops ordinary vote stacking, not a hostile process running as the user. The rules for who may approve are kernel, so a template cannot widen them, and no template can give a member a permission. The proposal is itself a tracked record: proposed, approved, rejected or withdrawn. Every record is stamped with the template revision in force when it was appended, and an open instance finishes under the revision it opened with.

    **Rendering to members.** A policy is shown as data, never as instructions. The text is fixed klatch sentences with only checked values slotted in: names matching `[a-z][a-z0-9-]{0,23}` that collide with no command, built-in word or confusable spelling, and closed enumerations. Free text written by a member appears in no instruction. A kind's description is shown only on request, inside the data notice, flattened and with hidden characters escaped. A room may teach at most 16 words and the whole text has a byte cap, so an amendment cannot grow every session's context without bound.

    **Today's features on the primitives.**

    | Today | On the primitives |
    |---|---|
    | ask, offer | kind with machine open, leased, answered, closed; lease `ask:N` |
    | light question | the same with fewer states; promotion opens an ask that refers to it |
    | goal and parts | kind with a machine; parts are records that refer to it |
    | fact, checkpoint, note | kind with no machine; a view |
    | working, parked, status | kind with quiet delivery (#3248) |
    | handoff | kind with wake delivery to its addressee |
    | finished, ready, done | transition by the lease holder |
    | pr and merged lines | view derived from the lease `pr:N` and its release note (#3248); old lines keep folding |
    | path claims, claim waits | leases with anchors, and waits; anchor checking stays a kernel adapter |
    | task list, boards, briefing | views |
    | merge queue | view and machine in the default template |
    | `merge:main` reserved to the integrator | policy: lease pattern reserved to a role |
    | reply priority (`answer to #N`, `closed #N`) | read from the delivery class and the transition, not from text |
    | ask lease, escalation, lapse | deadlines on states, with the values as policy |
    | rules router, mediator, facilitator | ordinary members that read views; outside the core |
    | librarian role, stops, budgets, rate, labels, DMs, seats, receipts | kernel, not templatable below today's rules |
    | member kind | display field, unchanged |
    | `lobby` | a setting for the default room; the literal leaves the core |

    **The boundary for merge queue, integrator, router and mediator (#3249).** Decided (owner, 2026-12-24): the core keeps the generic pieces (leases, a lease pattern reserved to a role, views, stuck-case events). The merge queue and pull request words become part of the default template, so behaviour does not change. The integrator's merging loop, the router, the mediator and the facilitator move to a separate package that uses only the public interface; the router and mediator are already pure functions of structured facts. The non-goal "not an orchestrator or merge gate" then holds in the core. These four ship in the same install and are on by default, with no extra setup; each can be switched off or replaced separately (all, some or none), using only the public interface. A quorum may switch them only where the human has not set them: a choice the human made is pinned. #863 and #868 continue unchanged, and the move comes after them.

    **Templates.** Default: today's words and behaviour. Planner with isolated workers: a planner role splits a goal into parts, each part is leased by one worker, workers post results to the planner and not to each other. Task lock with external check: a task is a lease, and it closes only on a record from a designated checker that names the lease token; klatch records the check and does not run it. Selecting a template is an amendment and is approved the same way. klatch reports counts by kind, state and revision, and does not choose or grade a process.

    **What the primitives cannot express.** Whether work is truly done (an attestation is evidence, #3255). Enforcement outside the substrate (files, shells, the code host). Weighting by authority or expertise, and quorums on the quality of content. Guarded or computed transitions. Transactions across rooms. Planning and dispatch, which are non-goals. Real-time guarantees.

    **Migrating the store.** Add, through the store's ordinary migrations: a `templates` table (room, revision, document, proposer, approver, time; append-only), a nullable template revision on messages, and the lease token counter. No row is rewritten: a message with no `kind` is read by the frozen grammar of the default template, so history folds as before. The wire only gains optional fields.

    **Order, each step approved on its own.** Subtract (#3247, #3248). Record `kind` and `payload` for the built-in words with no behaviour change, with a test that folds by text and by kind agree on the same log. Express the default template as data and remove the word parsing from the store, claims and priority. Add proposals and approval. Add a second template only after the bench (#3060) shows it helps.

    **Owner decisions (2026-12-24).** (1) The eight primitives, machines as tables with no conditions. (2) Amendments by member quorum with a human veto, as above. (3) The #3249 boundary, with the four add-ons on by default and switchable. (4) Templates, add-on choices and pins are per room, with no store-wide layer. (5) A template is imported from a file only by an explicit human command. (6) Only the default template ships until the bench shows a second one helps.

    **Still open for the build.** Who counts as an active member for the quorum, and how the human learns of a change in time to veto it.
